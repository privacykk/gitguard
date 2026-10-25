//! `gitguard` CLI 的实现（协议层）。
//!
//! 只做协议层工作：校验参数、完整读取 Hook stdin、逐行解析 ref、按配置走确认流程、
//! 把结果映射为稳定退出码。这里不实现策略判断，也不把外部输入拼进 shell 命令。
//!
//! 两种调用方式：
//! - `gitguard hook pre-push <remote-name> <remote-url>`：真实 Hook 模式。
//!   有控制终端（在终端里执行 `git push`）时直接在终端确认；没有控制终端
//!   （SourceTree、VS Code、CI 等）时通过 IPC 请求桌面端确认。
//!   桌面端写出的 Hook 还会额外传 `--repository-id <uuid>`，用于把 Hook 与配置里
//!   的登记记录对应起来；配置记录丢失时据此拒绝静默放行。
//! - `gitguard hook pre-push --policy <allow|deny|confirm|unavailable>`：Week 1 的
//!   原型调试模式，不读配置、不发 IPC，仅用于测试与排查。
//!
//! 无论走哪条确认通道，确认完成后都会重新校验 ref 未被移动，然后返回退出码 0，
//! 让原本的 `git push` 自己把数据推上去——这样终端与图形客户端都能看到真实的
//! 推送进度和凭据交互，也不需要 GitGuard 再执行一次 push。

mod terminal;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gitguard_audit::{reason, AuditChannel, AuditEventKind, AuditResult, AuditSubject};
use gitguard_config::{AppConfig, IdentityConfigStatus, RepoConfig, RepositoryMatch};
use gitguard_core::{
    CliExitCode, ConfirmationDecision, Decision, GitGuardError, PushConfirmationRequest, RefUpdate,
};
use gitguard_policy::{
    evaluate, evaluate_push, policy_reason, BranchRule, IdentityState, PolicyInput,
    PrototypePolicy, RemoteState, RewriteState,
};
use uuid::Uuid;

/// 确认超时至少留 1 秒：配置里写 0 时仍给桌面端一个响应机会，
/// 超时只会导致 fail-closed，但把 0 直接交给 socket API 会变成参数错误。
const MIN_CONFIRMATION_TIMEOUT_SECS: u64 = 1;

/// 一次执行的最终走向。
///
/// 区分 [`Outcome::Allow`] 与 [`Outcome::AllowAfterConfirmation`] 是为了在
/// 终端上给出准确的提示：前者表示不需要确认（保护关闭或受控推送），
/// 后者表示用户刚刚确认过，接下来由原本的 `git push` 继续完成推送。
enum Outcome {
    /// 明确放行本次 push。
    Allow,
    /// 用户已确认且 ref 已重新校验，退出码 0 让原 Git 进程继续推送。
    AllowAfterConfirmation,
    /// 明确拒绝。
    Reject(CliExitCode),
}

/// 一次推送的审计上下文。
///
/// 只负责记录，不参与任何判定：写失败只往 `stderr` 加一行提示，
/// 当前的 `Outcome` 与退出码保持不变。审计目录不可用时同样只提示一次。
struct AuditTrail {
    subject: AuditSubject,
    path: Option<PathBuf>,
}

impl AuditTrail {
    fn new(repo_key: &str, args: &HookArgs, updates: &[RefUpdate]) -> Self {
        let path = gitguard_config::config_dir()
            .ok()
            .map(|dir| gitguard_audit::audit_file_path(&dir));
        Self {
            subject: AuditSubject::new(
                repo_key,
                args.repository_id.as_deref(),
                args.remote_name.as_deref().unwrap_or_default(),
                args.remote_url.as_deref().unwrap_or_default(),
                updates.len(),
            ),
            path,
        }
    }

    fn is_enabled(&self) -> bool {
        self.path.is_some()
    }

    /// 追加一条事件；写入与保留清理失败都只记录错误，不改变推送结果。
    fn record<W: Write>(
        &self,
        stderr: &mut W,
        event: AuditEventKind,
        result: AuditResult,
        reason_code: &str,
        request_id: Option<&str>,
        channel: AuditChannel,
    ) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let timestamp = now_epoch_secs();
        let record = self
            .subject
            .event(timestamp, event, result, reason_code, request_id, channel);
        if let Err(error) = gitguard_audit::append_event_to(path, &record) {
            report(
                stderr,
                &format!("gitguard: could not write the audit record: {error}"),
            );
            return;
        }
        if let Err(error) = gitguard_audit::enforce_retention_at(path, timestamp) {
            report(
                stderr,
                &format!("gitguard: could not apply the audit retention policy: {error}"),
            );
        }
    }
}

/// 进程入口：把执行结果统一转换成退出码，并保证错误只写 `stderr`。
///
/// - `args` 是 argv（包含程序名），`input` 通常是 Hook stdin，`stderr` 是错误输出；
/// - 只有 `Allow` 返回 0；其他判定或错误都会写一行提示并返回非零，
///   因此不存在「出错但 push 继续」的路径；
/// - 泛型参数让单元测试能用内存缓冲区代替真实 IO。
pub fn run<I, S, R, W>(args: I, input: &mut R, stderr: &mut W) -> i32
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    R: Read,
    W: Write,
{
    finish(execute(args, input, stderr), stderr)
}

/// 所有写往 `stderr` 的文本都先过一道与审计/诊断相同的脱敏（[`gitguard_audit::redact_field`]）：
/// 抹掉 URL 凭据、`KEY=VALUE` 秘密与已知 Token 前缀，过滤控制字符与 ANSI/bidi，
/// 并截断到单行上限。固定文案（无秘密）原样通过，只有含外部输入的错误会被收敛。
fn report<W: Write>(stderr: &mut W, message: &str) {
    let _ = writeln!(stderr, "{}", gitguard_audit::redact_field(message));
}

/// 把执行结果写成提示与退出码：这是「结果 → 进程状态」的唯一映射点。
fn finish<W: Write>(outcome: gitguard_core::Result<Outcome>, stderr: &mut W) -> i32 {
    match outcome {
        Ok(Outcome::Allow) => CliExitCode::Success.as_i32(),
        Ok(Outcome::AllowAfterConfirmation) => {
            // 确认之后由原来的 git push 继续发送数据，因此这里必须返回 0。
            report(
                stderr,
                "gitguard: push confirmed; continuing with the original git push",
            );
            CliExitCode::Success.as_i32()
        }
        Ok(Outcome::Reject(exit_code)) => {
            report(stderr, "gitguard: push rejected");
            exit_code.as_i32()
        }
        Err(error) => {
            let exit_code = exit_code_for_error(&error);
            report(stderr, &format!("gitguard: {error}"));
            exit_code.as_i32()
        }
    }
}

/// 一次完整处理：解析参数 → 读完 stdin → 解析 ref → 走原型策略或确认流程。
fn execute<I, S, R, W>(args: I, input: &mut R, stderr: &mut W) -> gitguard_core::Result<Outcome>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    R: Read,
    W: Write,
{
    let args = parse_args(args)?;
    let mut raw_input = String::new();
    input
        .read_to_string(&mut raw_input)
        .map_err(|error| GitGuardError::Io(format!("could not read hook stdin: {error}")))?;
    let updates = parse_hook_input(&raw_input)?;

    match args.policy {
        // 原型调试模式：不读配置、不发 IPC，保持 Week 1 的行为。
        Some(policy) => match evaluate(policy, &updates)?.decision {
            Decision::Allow => Ok(Outcome::Allow),
            Decision::Deny => Ok(Outcome::Reject(CliExitCode::Denied)),
            Decision::RequireConfirmation => Ok(Outcome::Reject(CliExitCode::ConfirmationRequired)),
        },
        None => request_confirmation(&args, &updates, stderr),
    }
}

/// 真实 Hook 模式：按配置与运行环境决定在哪确认。
///
/// 确认通道的选择完全依靠「能不能打开控制终端」：
/// - 终端里执行 `git push`：进程有控制终端，直接在终端展示并确认；
/// - SourceTree / VS Code / CI：没有控制终端，降级到桌面端确认。
///
/// 任何一步失败——读配置、解析仓库、列提交、连不上桌面端、超时、响应非法——
/// 都会向上返回错误并由 [`run`] 转成非零退出码，绝不静默放行。
fn request_confirmation<W: Write>(
    args: &HookArgs,
    updates: &[RefUpdate],
    stderr: &mut W,
) -> gitguard_core::Result<Outcome> {
    let working_dir = std::env::current_dir().map_err(|error| {
        GitGuardError::Io(format!("could not read the current directory: {error}"))
    })?;
    let repo_path = gitguard_git::repo_canonical_path(&working_dir)?;
    let repo_key = path_to_key(&repo_path)?;

    let config = gitguard_config::load_config()?;
    let remote_name = args.remote_name.as_deref().unwrap_or_default();

    // 解析登记记录：带 id 先按 id 查，不带 id 按规范路径查。
    // 记录丢失（Hook 有 id 但配置无对应记录）时无法知道用户原本的开关，按「需要确认」处理。
    let matched =
        gitguard_config::resolve_repository(&config, repo_key, args.repository_id.as_deref());
    let (record, protection, repo) = match matched {
        RepositoryMatch::Found(found) => (
            Some(found.repository_id.as_str()),
            Some(found.push_confirmation_enabled),
            Some(found),
        ),
        RepositoryMatch::RecordMissing => (None, Some(true), None),
        RepositoryMatch::Unregistered => (None, None, None),
    };

    // 收集本次 push 的全部事实，交给纯逻辑的策略层按优先级裁决。
    let rewrites: Vec<RewriteState> = updates
        .iter()
        .map(|update| rewrite_state(&repo_path, update))
        .collect();
    let branch_rules: Vec<BranchRule> = repo
        .map(|repo| {
            repo.branch_rules
                .iter()
                .map(|rule| BranchRule {
                    pattern: rule.pattern.clone(),
                    decision: rule.decision,
                })
                .collect()
        })
        .unwrap_or_default();
    let remote = remote_state(repo, &repo_path, remote_name);
    let identity = identity_state(&config, &repo_path, remote_name, updates);

    let input = PolicyInput {
        emergency_disabled: config.global.emergency_push_disabled,
        updates,
        rewrites: &rewrites,
        repository_record: record,
        repository_protection: protection,
        unregistered_default: if config
            .global
            .require_confirmation_for_unregistered_repositories
        {
            Decision::RequireConfirmation
        } else {
            Decision::Allow
        },
        remote,
        identity,
        denied_identity_ids: &config.global.denied_identity_ids,
        branch_rules: &branch_rules,
    };
    let result = evaluate_push(&input)?;

    match result.decision {
        Decision::Allow => return Ok(Outcome::Allow),
        Decision::Deny => {
            // 明确拒绝：只回显稳定原因码，不拼入任何未过滤的外部输入。
            report(
                stderr,
                &format!("gitguard: push blocked by policy ({})", result.reason_code),
            );
            return Ok(Outcome::Reject(CliExitCode::Denied));
        }
        Decision::RequireConfirmation => {}
    }

    // 需要确认：记录丢失时提示用户重新登记（不带 id 的旧脚本 / 配置回滚）。
    // 提示里不拼仓库路径，避免输出未过滤的输入。
    if result.reason_code == policy_reason::REPOSITORY_RECORD_MISSING {
        report(
            stderr,
            "gitguard: no GitGuard record matches this repository's hook (the config was removed \
             or the directory moved); confirmation is still required, re-add the repository in \
             the desktop app to restore its setting",
        );
    }

    // 只读诊断：绑定身份与仓库实际生效的 Git 配置不一致时提示一行。
    // 终端与桌面两条确认通道都会经过这里，且警告不参与判定（见函数注释）。
    report_identity_config_warnings(stderr, &config, repo, &repo_path);

    let timeout = Duration::from_secs(
        config
            .global
            .confirmation_timeout_seconds
            .max(MIN_CONFIRMATION_TIMEOUT_SECS),
    );

    let audit = AuditTrail::new(repo_key, args, updates);
    if !audit.is_enabled() {
        report(
            stderr,
            "gitguard: the audit log location is unavailable; the push decision is unaffected",
        );
    }

    // 1) 有控制终端：在终端里确认，桌面端不参与本次请求。
    if terminal::is_available() {
        audit.record(
            stderr,
            AuditEventKind::RequestCreated,
            AuditResult::Pending,
            reason::CONFIRMATION_REQUIRED,
            None,
            AuditChannel::Terminal,
        );

        // 列提交失败与其它错误需要区分原因码，因此单独记录预览是否抛错。
        let mut preview_failed = false;
        let decision = terminal::confirm_with(
            || match build_terminal_preview(&repo_path, args, updates) {
                Ok(preview) => Ok(preview),
                Err(error) => {
                    preview_failed = true;
                    Err(error)
                }
            },
            timeout,
        );

        match decision {
            Err(error) => {
                let reason_code = if preview_failed {
                    reason::COMMIT_LIST_UNAVAILABLE
                } else {
                    reason_for_error(&error)
                };
                audit.record(
                    stderr,
                    AuditEventKind::Failure,
                    AuditResult::Rejected,
                    reason_code,
                    None,
                    AuditChannel::Terminal,
                );
                return Err(error);
            }
            Ok(Some(terminal::Decision::Confirmed)) => {
                // 确认与真正推送之间还有时间差，必须确认 ref 没有被移走。
                if let Err(error) = gitguard_git::verify_push_preconditions(&repo_path, updates) {
                    audit.record(
                        stderr,
                        AuditEventKind::Failure,
                        AuditResult::Rejected,
                        reason::REFS_CHANGED,
                        None,
                        AuditChannel::Terminal,
                    );
                    return Err(error);
                }
                audit.record(
                    stderr,
                    AuditEventKind::Confirmed,
                    AuditResult::Allowed,
                    reason::USER_CONFIRMED,
                    None,
                    AuditChannel::Terminal,
                );
                return Ok(Outcome::AllowAfterConfirmation);
            }
            // 取消与超时都是明确的不确认，一律按拒绝处理。
            Ok(Some(terminal::Decision::Declined)) => {
                audit.record(
                    stderr,
                    AuditEventKind::Cancelled,
                    AuditResult::Rejected,
                    reason::USER_CANCELLED,
                    None,
                    AuditChannel::Terminal,
                );
                return Ok(Outcome::Reject(CliExitCode::Denied));
            }
            Ok(Some(terminal::Decision::TimedOut)) => {
                audit.record(
                    stderr,
                    AuditEventKind::Timeout,
                    AuditResult::Rejected,
                    reason::CONFIRMATION_TIMEOUT,
                    None,
                    AuditChannel::Terminal,
                );
                return Ok(Outcome::Reject(CliExitCode::Denied));
            }
            // 二次判断时终端消失：记录一次通道失败，然后照常降级到桌面端。
            Ok(None) => {
                audit.record(
                    stderr,
                    AuditEventKind::Failure,
                    AuditResult::Pending,
                    reason::TERMINAL_UNAVAILABLE,
                    None,
                    AuditChannel::Terminal,
                );
            }
        }
    }

    // 2) 没有控制终端（图形客户端、CI）：请求桌面端确认。
    let request = PushConfirmationRequest {
        request_id: uuid::Uuid::new_v4().to_string(),
        repository_path: path_to_key(&repo_path)?.to_string(),
        remote_name: args.remote_name.clone().unwrap_or_default(),
        remote_url: args.remote_url.clone().unwrap_or_default(),
        ref_updates: updates.to_vec(),
        timestamp_epoch_secs: now_epoch_secs(),
    };
    let request_id = request.request_id.clone();
    audit.record(
        stderr,
        AuditEventKind::RequestCreated,
        AuditResult::Pending,
        reason::CONFIRMATION_REQUIRED,
        Some(&request_id),
        AuditChannel::Desktop,
    );

    // 图形客户端只能在输出面板里看到这行提示，否则用户不知道卡在哪里。
    report(
        stderr,
        &format!(
            "gitguard: waiting for confirmation in the GitGuard desktop app (timeout {timeout:?})"
        ),
    );

    let socket_path = match gitguard_ipc::default_socket_path() {
        Ok(path) => path,
        Err(error) => {
            audit.record(
                stderr,
                AuditEventKind::Failure,
                AuditResult::Rejected,
                reason::IPC_UNAVAILABLE,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            return Err(error);
        }
    };

    let response = match gitguard_ipc::send_confirmation_request(&socket_path, &request, timeout) {
        Ok(response) => response,
        Err(error) => {
            audit.record(
                stderr,
                AuditEventKind::Failure,
                AuditResult::Rejected,
                reason::IPC_UNAVAILABLE,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            return Err(error);
        }
    };

    // 响应必须对得上本次请求；对不上说明串了会话，按 IPC 失败处理。
    if response.request_id != request.request_id {
        audit.record(
            stderr,
            AuditEventKind::Failure,
            AuditResult::Rejected,
            reason::REQUEST_MISMATCH,
            Some(&request_id),
            AuditChannel::Desktop,
        );
        return Err(GitGuardError::IpcError(
            "the desktop app returned a response for a different request".into(),
        ));
    }

    match response.decision {
        ConfirmationDecision::Confirmed => {
            // 真正执行推送的是原始 git push，放行前再校验一次 ref。
            if let Err(error) = gitguard_git::verify_push_preconditions(&repo_path, updates) {
                audit.record(
                    stderr,
                    AuditEventKind::Failure,
                    AuditResult::Rejected,
                    reason::REFS_CHANGED,
                    Some(&request_id),
                    AuditChannel::Desktop,
                );
                return Err(error);
            }
            audit.record(
                stderr,
                AuditEventKind::Confirmed,
                AuditResult::Allowed,
                reason::USER_CONFIRMED,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            Ok(Outcome::AllowAfterConfirmation)
        }
        ConfirmationDecision::Cancelled => {
            audit.record(
                stderr,
                AuditEventKind::Cancelled,
                AuditResult::Rejected,
                reason::USER_CANCELLED,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            Ok(Outcome::Reject(CliExitCode::Denied))
        }
        ConfirmationDecision::Timeout => {
            audit.record(
                stderr,
                AuditEventKind::Timeout,
                AuditResult::Rejected,
                reason::CONFIRMATION_TIMEOUT,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            Ok(Outcome::Reject(CliExitCode::Denied))
        }
        // 取消、超时、内部错误一律按拒绝处理。
        ConfirmationDecision::Error => {
            audit.record(
                stderr,
                AuditEventKind::Failure,
                AuditResult::Rejected,
                reason::CONFIRMATION_FAILED,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            Ok(Outcome::Reject(CliExitCode::Denied))
        }
    }
}

/// 把单条 ref 更新折算为策略层的改写结论。
///
/// 删除远端 ref 单独返回 [`RewriteState::Deletion`]（不丢弃已有提交，但也不是快进），
/// 由策略层的分支规则与开关档裁决；`gitguard_git::rewrites_remote_history` 把
/// 「无法判断」也归为 `true`（fail-closed），这里映射为 [`RewriteState::Rewrites`]。
fn rewrite_state(repo_path: &Path, update: &RefUpdate) -> RewriteState {
    if update.is_deletion() {
        RewriteState::Deletion
    } else if gitguard_git::rewrites_remote_history(repo_path, update) {
        RewriteState::Rewrites
    } else {
        RewriteState::FastForward
    }
}

/// 比较目标 remote 与登记快照，得出 [`RemoteState`]。
///
/// 未命中登记记录、或登记过但从未同步过快照时，沿用现有契约按 [`RemoteState::Valid`]
/// 处理（不会因此把高风险改写放过去——那在第 4~5 层仍会被挡），但这一让步必须在
/// SECURITY 的「已知削弱点」里登记：没同步过快照的仓库不触发 `remote_invalid`。
/// 只有确实记录了快照时，才比较名称与 URL；读不到或不一致一律 fail-closed。
fn remote_state(repo: Option<&RepoConfig>, repo_path: &Path, remote_name: &str) -> RemoteState {
    let snapshot = match repo {
        Some(repo) if !repo.remotes.is_empty() => &repo.remotes,
        _ => return RemoteState::Valid,
    };
    if remote_name.is_empty() {
        return RemoteState::Unknown;
    }
    match gitguard_git::push_url(repo_path, remote_name) {
        Ok(Some(url)) => match snapshot.iter().find(|record| record.name == remote_name) {
            Some(record) if gitguard_config::remote_urls_match(&record.url, &url) => {
                RemoteState::Valid
            }
            Some(_) => RemoteState::UrlChanged,
            // 推送到一个未登记过快照的 remote：无法用旧记录背书，按失效处理。
            None => RemoteState::NameMissing,
        },
        // Git 读不到该 remote（异常时序）：按无法判断处理。
        Ok(None) => RemoteState::Unknown,
        Err(_) => RemoteState::Unknown,
    }
}

/// 用待推送提交的 committer email 判定身份。
fn identity_state(
    config: &AppConfig,
    repo_path: &Path,
    remote_name: &str,
    updates: &[RefUpdate],
) -> IdentityState {
    match gitguard_git::collect_committer_emails(repo_path, remote_name, updates) {
        Ok(emails) => identity_state_for_emails(config, &emails),
        // 读不到提交就是「无法判断」，不能猜一个身份上去。
        Err(_) => IdentityState::Unresolved,
    }
}

/// 把已去重的 committer 邮箱列表折算成 [`IdentityState`]（纯逻辑，不读 Git）。
///
/// 只有一个**形状合法**的邮箱且能在配置里命中已登记身份 → [`IdentityState::Known`]；
/// 邮箱形状合法但未登记 → [`IdentityState::Unbound`]；没有任何待推送提交（纯删除）也按
/// Unbound；邮箱形状非法（不含 `@`、含空白或控制字符等，口径见
/// [`gitguard_config::is_valid_email`]）、多个不一致的邮箱 →
/// [`IdentityState::Unresolved`]（fail-closed，不会被后面的开关档放过去）。
fn identity_state_for_emails(config: &AppConfig, emails: &[String]) -> IdentityState {
    match emails {
        [email] => {
            // 形状校验与登记侧共用同一个入口：非法邮箱不能落到 Unbound，
            // 否则它既躲过身份禁令（只认 Known）又躲过 identity_unresolved，
            // 直接回落到仓库开关 / 全局默认被放行。
            if !gitguard_config::is_valid_email(email) {
                return IdentityState::Unresolved;
            }
            match gitguard_config::find_identity_by_email(config, email) {
                Some(identity) => IdentityState::Known(identity.identity_id.clone()),
                None => IdentityState::Unbound,
            }
        }
        [] => IdentityState::Unbound,
        _ => IdentityState::Unresolved,
    }
}

/// 把绑定身份与仓库实际生效的 `user.name` / `user.email` 比一下，只输出一行警告。
///
/// 这是**只读诊断**，与策略链完全无关：
/// - 不改决策、不改退出码、不写任何 Git 配置、不做网络探测；
/// - 读不到 Git 配置时按「无法判断」提示（`identity_config_unresolved`），
///   绝不因此把一次本来该确认的推送变成拒绝，也绝不报「正常」；
/// - 未绑定（既没有显式目标也没有全局默认身份）时什么都不说，避免噪音；
/// - 输出统一走 [`report`]，因此和审计、其它 stderr 文本共用同一套脱敏与控制字符过滤。
///
/// 稳定码只有两个：`identity_config_mismatch`（预期与实际不一致）、
/// `identity_config_unresolved`（绑定指向的身份已被删除/停用，或读不到 Git 配置）。
fn report_identity_config_warnings<W: Write>(
    stderr: &mut W,
    config: &AppConfig,
    repo: Option<&RepoConfig>,
    repo_path: &Path,
) {
    let Some(repo) = repo else { return };
    // 没有生效身份可比时直接返回，省下一次 Git 进程；这一步与
    // `check_identity_config` 的前两个分支一致（broken / unbound 都不需要读 Git）。
    let (expected, binding_broken) = gitguard_config::effective_identity(config, repo);
    if binding_broken {
        report(
            stderr,
            "gitguard: [identity_config_unresolved] this repository is bound to an identity that \
             was removed or disabled; the desktop app shows the details",
        );
        return;
    }
    let Some(expected) = expected else {
        return;
    };
    let effective = match gitguard_git::effective_identity(repo_path) {
        Ok(effective) => effective,
        Err(_) => {
            // 原始错误只说「读不到」；具体原因（路径、stderr）不拼进给用户的输出。
            report(
                stderr,
                "gitguard: [identity_config_unresolved] could not read this repository's git \
                 identity configuration; no conclusion is drawn",
            );
            return;
        }
    };
    let actual_name = effective.name.as_deref().unwrap_or_default();
    let actual_email = effective.email.as_deref().unwrap_or_default();
    if gitguard_config::check_identity_config(config, repo, Some((actual_name, actual_email)))
        != IdentityConfigStatus::GitConfigMismatch
    {
        return;
    }
    let mut message = format!(
        "gitguard: [identity_config_mismatch] bound identity \"{} <{}>\" does not match this \
         repository's git config \"{} <{}>\"",
        expected.name, expected.email, actual_name, actual_email
    );
    if effective.env_override {
        message.push_str("; git identity environment variables are set and may override both");
    }
    report(stderr, &message);
}

/// 把错误类型映射成审计原因码；只用于说明失败原因，不参与判定。
fn reason_for_error(error: &GitGuardError) -> &'static str {
    match error {
        GitGuardError::InvalidInput(_) => reason::INVALID_INPUT,
        GitGuardError::PolicyUnavailable(_) => reason::POLICY_UNAVAILABLE,
        GitGuardError::Io(_) => reason::IO_ERROR,
        GitGuardError::Internal(_) => reason::INTERNAL_ERROR,
        GitGuardError::IpcError(_) => reason::IPC_UNAVAILABLE,
    }
}

/// 收集终端确认界面需要的数据（每个 ref 的待推送提交）。
///
/// 列不出提交就无法让用户判断「要推什么」，此时直接返回错误而不是让用户盲签。
fn build_terminal_preview(
    repo_path: &Path,
    args: &HookArgs,
    updates: &[RefUpdate],
) -> gitguard_core::Result<terminal::Preview> {
    let mut refs = Vec::with_capacity(updates.len());
    // 真实模式下 remote 名一定存在（`parse_args` 已校验）；原型模式不走这里。
    let remote_name = args.remote_name.as_deref().unwrap_or_default();
    for update in updates {
        // 删除远端 ref 时本地没有对象，不需要（也无法）列提交。
        let commits = if update.is_deletion() {
            Vec::new()
        } else {
            gitguard_git::list_commits(
                repo_path,
                remote_name,
                &update.remote_oid,
                &update.local_oid,
            )?
        };
        refs.push(terminal::PreviewRef {
            update: update.clone(),
            commits,
            // 只影响风险提示：无法判断时按「可能改写」展示，不改变放行结果。
            rewrites_history: gitguard_git::rewrites_remote_history(repo_path, update),
        });
    }

    Ok(terminal::Preview {
        repository_path: path_to_key(repo_path)?.to_string(),
        remote_name: args.remote_name.clone().unwrap_or_default(),
        remote_url: args.remote_url.clone().unwrap_or_default(),
        refs,
    })
}

/// 把仓库路径转成配置里使用的字符串键。
fn path_to_key(path: &Path) -> gitguard_core::Result<&str> {
    path.to_str().ok_or_else(|| {
        GitGuardError::InvalidInput(format!(
            "repository path {} is not valid UTF-8",
            path.display()
        ))
    })
}

/// 当前 Unix 时间戳（秒）；仅用于展示请求时间，不参与任何判定。
fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// 解析后的 `hook pre-push` 参数。
struct HookArgs {
    /// `Some` 表示 Week 1 原型调试模式（不走配置与 IPC）。
    policy: Option<PrototypePolicy>,
    /// Hook 脚本写入的仓库 id；旧版脚本没有这个参数。
    repository_id: Option<String>,
    /// Git 传入的 remote 名称；原型模式下可以不传。
    remote_name: Option<String>,
    /// Git 传入的 remote URL；只用于展示。
    remote_url: Option<String>,
}

/// 校验并解析命令行参数。
///
/// - `args` 包含程序名本身（argv[0]），所以先 `skip(1)`；
/// - 固定前缀是 `hook pre-push`，其后可选 `--policy <值>` 与 `--repository-id <uuid>`；
/// - Git 调用 Hook 时会额外追加 `<remote-name> <remote-url>`，这里只接受
///   「两个都有或都没有」，且只做校验，不会执行 URL 里的内容；
/// - 真实模式（不带 `--policy`）必须拿到 Git 传入的 remote 信息，
///   否则无法让用户在确认界面上看清目标，直接按用法错误处理。
fn parse_args<I, S>(args: I) -> gitguard_core::Result<HookArgs>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    const USAGE: &str = "usage: gitguard hook pre-push [--policy <allow|deny|confirm|unavailable>] [--repository-id <uuid>] [remote-name remote-url]";

    let args: Vec<String> = args.into_iter().map(Into::into).skip(1).collect();
    if args.len() < 2 || args[0] != "hook" || args[1] != "pre-push" {
        return Err(GitGuardError::InvalidInput(USAGE.into()));
    }

    let mut index = 2;
    let mut policy = None;
    let mut repository_id = None;
    while let Some(flag) = args.get(index).map(String::as_str) {
        match flag {
            "--policy" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(GitGuardError::InvalidInput(USAGE.into()));
                };
                if policy.is_some() {
                    return Err(GitGuardError::InvalidInput(USAGE.into()));
                }
                policy = Some(value.parse()?);
            }
            "--repository-id" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(GitGuardError::InvalidInput(USAGE.into()));
                };
                if repository_id.is_some() {
                    return Err(GitGuardError::InvalidInput(USAGE.into()));
                }
                // 这个值来自仓库里的 Hook 脚本：形状不合法就不接受，避免拿它去匹配配置。
                if Uuid::parse_str(value).is_err() {
                    return Err(GitGuardError::InvalidInput(
                        "--repository-id must be a UUID".into(),
                    ));
                }
                repository_id = Some(value.clone());
            }
            _ => break,
        }
        index += 2;
    }

    // 剩下的参数是 Git 传入的 remote 名与 URL：要么不传，要么恰好两个。
    let (remote_name, remote_url) = match &args[index..] {
        [] => (None, None),
        [name, url] => (Some(name.clone()), Some(url.clone())),
        _ => {
            return Err(GitGuardError::InvalidInput(
                "Git must supply both remote-name and remote-url".into(),
            ));
        }
    };

    if policy.is_none() && remote_name.is_none() {
        return Err(GitGuardError::InvalidInput(
            "the real pre-push mode requires the remote-name and remote-url supplied by Git".into(),
        ));
    }

    Ok(HookArgs {
        policy,
        repository_id,
        remote_name,
        remote_url,
    })
}

/// 按行解析 Hook stdin。
///
/// stdin 为空说明调用方使用方式不对（或没有待推送的 ref），直接报错；
/// 不能当作「无事发生」而静默放行。
fn parse_hook_input(input: &str) -> gitguard_core::Result<Vec<RefUpdate>> {
    if input.is_empty() {
        return Err(GitGuardError::InvalidInput("hook stdin is empty".into()));
    }

    input
        .lines()
        .enumerate()
        .map(|(index, line)| parse_ref_update(line, index + 1))
        .collect()
}

/// 解析一行 ref 记录：必须恰好四个字段，且两个 OID 都合法。
///
/// - 先去掉行尾 `\r`（Windows 换行）再按空白切分；
/// - 任意一行非法都会拒绝整个请求，不会只跳过坏行。
fn parse_ref_update(line: &str, line_number: usize) -> gitguard_core::Result<RefUpdate> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 4 || fields.iter().any(|field| field.is_empty()) {
        return Err(GitGuardError::InvalidInput(format!(
            "hook stdin line {line_number} must contain four fields"
        )));
    }
    if !valid_oid(fields[1]) || !valid_oid(fields[3]) {
        return Err(GitGuardError::InvalidInput(format!(
            "hook stdin line {line_number} contains an invalid object ID"
        )));
    }

    Ok(RefUpdate {
        local_ref: fields[0].into(),
        local_oid: fields[1].into(),
        remote_ref: fields[2].into(),
        remote_oid: fields[3].into(),
    })
}

/// OID 只接受 40 位（SHA-1）或 64 位（SHA-256）十六进制字符串。
/// 这里只校验形状，不校验对象是否真的存在于仓库中。
fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// 错误类型到退出码的唯一映射点：新增错误变体必须同步这里与退出码测试。
fn exit_code_for_error(error: &GitGuardError) -> CliExitCode {
    match error {
        GitGuardError::InvalidInput(_) => CliExitCode::InvalidInput,
        GitGuardError::PolicyUnavailable(_) => CliExitCode::PolicyUnavailable,
        GitGuardError::Io(_) => CliExitCode::IoError,
        GitGuardError::Internal(_) => CliExitCode::InternalError,
        GitGuardError::IpcError(_) => CliExitCode::IpcError,
    }
}

// 单元测试直接调用 `run` 与解析函数，用 `Cursor` 模拟 stdin，不触碰真实 IO。
#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, Cursor};
    use std::process::Command;

    use super::*;

    /// 全零 OID：Git 用它表示「该位置没有对象」。
    const ZERO: &str = "0000000000000000000000000000000000000000";
    const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn args(policy: &str) -> Vec<String> {
        ["gitguard", "hook", "pre-push", "--policy", policy]
            .map(String::from)
            .into()
    }

    fn ordinary_update() -> String {
        format!("refs/heads/main {OID_A} refs/heads/main {OID_B}\n")
    }

    fn invoke(policy: &str, input: &str) -> (i32, String) {
        let mut input = Cursor::new(input.as_bytes());
        let mut stderr = Vec::new();
        let code = run(args(policy), &mut input, &mut stderr);
        (
            code,
            String::from_utf8(stderr).expect("stderr should be UTF-8"),
        )
    }

    #[test]
    fn maps_every_decision_to_a_stable_exit_code() {
        // 四种策略结果必须映射为固定退出码（0/1/2/4）。
        assert_eq!(invoke("allow", &ordinary_update()).0, 0);
        assert_eq!(invoke("deny", &ordinary_update()).0, 1);
        assert_eq!(invoke("confirm", &ordinary_update()).0, 2);
        assert_eq!(invoke("unavailable", &ordinary_update()).0, 4);
    }

    #[test]
    fn maps_ipc_errors_to_exit_code_seven() {
        // IPC 失败（桌面端未运行、超时等）不能让 push 继续，固定退出码 7。
        let error = GitGuardError::IpcError("desktop app is not running".into());
        assert_eq!(
            exit_code_for_error(&error).as_i32(),
            CliExitCode::IpcError.as_i32()
        );
        assert_eq!(exit_code_for_error(&error).as_i32(), 7);
    }

    #[test]
    fn stderr_notes_reuse_the_audit_redaction_for_urls_and_secrets() {
        // 含凭据的错误写 stderr 前必须走同一套脱敏，不回显密码。
        let error = GitGuardError::Internal(
            "could not reach remote https://user:secretpw@example.com/x.git".into(),
        );
        let mut stderr = Vec::new();
        let code = finish(Err(error), &mut stderr);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert_eq!(code, CliExitCode::InternalError.as_i32());
        assert!(!text.contains("secretpw"), "凭据不得出现在 stderr: {text}");
        assert!(
            text.contains("https://***@example.com/x.git"),
            "URL 应被脱敏: {text}"
        );
    }

    #[test]
    fn stderr_notes_strip_control_and_bidi_characters() {
        // 错误文本里的 ANSI / bidi 控符写盘前被过滤成空格，不能转义终端。
        let error = GitGuardError::Internal("boom\u{1b}[31mred\u{202e}".into());
        let mut stderr = Vec::new();
        finish(Err(error), &mut stderr);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains('\u{202e}'));
        assert!(text.contains("[31mred"), "只过滤控符，普通文本保留");
    }

    #[test]
    fn reads_all_refs_and_rejects_an_invalid_later_line() {
        // 第 1 行合法、第 2 行非法时，不能先处理完第 1 行就返回成功。
        let input = format!("{}\ninvalid\n", ordinary_update().trim_end());
        let (code, stderr) = invoke("allow", &input);
        assert_eq!(code, CliExitCode::InvalidInput.as_i32());
        assert!(stderr.contains("line 2"));
    }

    #[test]
    fn parses_multiple_creation_deletion_and_update_records() {
        // 三种常见形态：普通更新、新建（远端全零）、删除（本地全零）。
        let input = format!(
            "refs/heads/main {OID_A} refs/heads/main {OID_B}\n\
             refs/heads/new {OID_A} refs/heads/new {ZERO}\r\n\
             (delete) {ZERO} refs/heads/old {OID_B}\n"
        );
        let updates = parse_hook_input(&input).expect("valid hook input");
        assert_eq!(updates.len(), 3);
        assert!(!updates[0].is_creation());
        assert!(updates[1].is_creation());
        assert!(updates[2].is_deletion());
    }

    #[test]
    fn rejects_empty_blank_and_malformed_input() {
        for input in [
            "",
            "\n",
            "refs/heads/main\n",
            &ordinary_update().replace(OID_A, "xyz"),
        ] {
            assert_eq!(invoke("allow", input).0, CliExitCode::InvalidInput.as_i32());
        }
    }

    #[test]
    fn read_errors_and_invalid_utf8_do_not_allow() {
        // 模拟 stdin 读取失败（如管道断开）与非法 UTF-8，两者都必须 fail-closed。
        struct BrokenReader;
        impl Read for BrokenReader {
            fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken pipe"))
            }
        }

        let mut stderr = Vec::new();
        assert_eq!(
            run(args("allow"), &mut BrokenReader, &mut stderr),
            CliExitCode::IoError.as_i32()
        );
        assert_eq!(
            run(args("allow"), &mut Cursor::new([0xff]), &mut Vec::new()),
            CliExitCode::IoError.as_i32()
        );
    }

    #[test]
    fn rejects_missing_or_ambiguous_arguments() {
        // 缺少子命令、缺少策略值，或只给 remote 名不给 URL，都算参数错误。
        for arguments in [
            vec!["gitguard"],
            vec!["gitguard", "hook", "pre-push"],
            vec!["gitguard", "hook", "pre-push", "--policy"],
            vec![
                "gitguard", "hook", "pre-push", "--policy", "allow", "origin",
            ],
        ] {
            let code = run(
                arguments,
                &mut Cursor::new(ordinary_update()),
                &mut Vec::new(),
            );
            assert_eq!(code, CliExitCode::InvalidInput.as_i32());
        }
    }

    #[test]
    fn accepts_git_remote_arguments_without_executing_them() {
        // Git 传入的 URL 只是普通字符串：即使含 `;` 也不能被当成 shell 命令。
        let mut arguments = args("allow");
        arguments.extend([
            "origin".into(),
            "file:///tmp/remote.git;not-a-command".into(),
        ]);
        let code = run(
            arguments,
            &mut Cursor::new(ordinary_update()),
            &mut Vec::new(),
        );
        assert_eq!(code, CliExitCode::Success.as_i32());
    }

    #[test]
    fn real_mode_requires_the_remote_arguments_git_provides() {
        // 不带 --policy 时是真实 Hook 模式，缺 remote 信息就无法让用户看清推送目标。
        let parsed = parse_args(["gitguard", "hook", "pre-push"]);
        assert!(matches!(parsed, Err(GitGuardError::InvalidInput(_))));
    }

    #[test]
    fn real_mode_parses_remote_arguments() {
        let parsed = parse_args([
            "gitguard",
            "hook",
            "pre-push",
            "origin",
            "git@example.com:team/project.git",
        ])
        .expect("real mode arguments should parse");

        assert!(parsed.policy.is_none(), "真实模式不得隐含任何原型策略");
        assert_eq!(parsed.repository_id, None, "旧版脚本不带仓库 id");
        assert_eq!(parsed.remote_name.as_deref(), Some("origin"));
        assert_eq!(
            parsed.remote_url.as_deref(),
            Some("git@example.com:team/project.git")
        );
    }

    #[test]
    fn parses_the_repository_id_written_into_the_hook() {
        let parsed = parse_args([
            "gitguard",
            "hook",
            "pre-push",
            "--repository-id",
            "00000000-0000-4000-8000-000000000000",
            "origin",
            "git@example.com:team/project.git",
        ])
        .expect("hook arguments with a repository id should parse");

        assert_eq!(
            parsed.repository_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000000")
        );
        assert_eq!(parsed.remote_name.as_deref(), Some("origin"));
    }

    #[test]
    fn rejects_a_repository_id_that_is_not_a_uuid() {
        // 这个值会被拿去匹配配置记录，形状不合法就宁可直接拒绝，也不要猜。
        for arguments in [
            vec!["gitguard", "hook", "pre-push", "--repository-id"],
            vec![
                "gitguard",
                "hook",
                "pre-push",
                "--repository-id",
                "not-a-uuid",
                "origin",
                "file:///tmp/remote.git",
            ],
            vec![
                "gitguard",
                "hook",
                "pre-push",
                "--repository-id",
                "00000000-0000-4000-8000-000000000000",
                "--repository-id",
                "00000000-0000-4000-8000-000000000001",
                "origin",
                "file:///tmp/remote.git",
            ],
        ] {
            let code = run(
                arguments,
                &mut Cursor::new(ordinary_update()),
                &mut Vec::new(),
            );
            assert_eq!(code, CliExitCode::InvalidInput.as_i32());
        }
    }

    #[test]
    fn confirmation_lets_the_original_push_continue() {
        // 终端或桌面端确认后，由原来的 git push 继续推送，因此 Hook 必须返回 0。
        let mut stderr = Vec::new();
        let code = finish(Ok(Outcome::AllowAfterConfirmation), &mut stderr);
        assert_eq!(code, CliExitCode::Success.as_i32());
        let message = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(message.contains("confirmed"));
        assert!(!message.contains("rejected"));
    }

    /// 运行 Git 并返回原始输出；三个环境变量隔离用户配置与交互提示。
    fn try_git(cwd: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .expect("execute git")
    }

    fn git(cwd: &Path, args: &[&str]) {
        let output = try_git(cwd, args);
        assert!(
            output.status.success(),
            "git {args:?} failed:\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// 在临时仓库里提交一次并返回完整 OID。
    fn commit(root: &Path, subject: &str) -> String {
        fs::write(root.join("file.txt"), format!("{subject}\n")).expect("write test file");
        git(root, &["add", "file.txt"]);
        git(root, &["commit", "-m", subject]);
        let output = try_git(root, &["rev-parse", "HEAD"]);
        assert!(output.status.success(), "rev-parse HEAD failed");
        String::from_utf8(output.stdout)
            .expect("git stdout should be UTF-8")
            .trim()
            .to_owned()
    }

    #[test]
    fn terminal_preview_marks_non_fast_forward_updates_as_rewrites() {
        // 接线测试：build_terminal_preview 必须把祖先关系结论传进 rewrites_history，
        // 且两处调用共用同一个判断（写反参数会让这里的断言失败）。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let root = temp.path().join("repo");
        fs::create_dir(&root).expect("create repository directory");
        git(&root, &["init", "-b", "main"]);
        git(&root, &["config", "user.name", "GitGuard Test"]);
        git(&root, &["config", "user.email", "gitguard@example.invalid"]);
        let base = commit(&root, "base commit");
        git(&root, &["checkout", "-b", "remote-only", &base]);
        let remote = commit(&root, "remote only commit");
        git(&root, &["checkout", "main"]);
        let local = commit(&root, "local only commit");

        let args = HookArgs {
            policy: None,
            repository_id: None,
            remote_name: Some("origin".into()),
            remote_url: Some("file:///tmp/remote.git".into()),
        };
        let updates = [
            // 远端有本地没有的提交：非快进。
            RefUpdate {
                local_ref: "refs/heads/main".into(),
                local_oid: local.clone(),
                remote_ref: "refs/heads/main".into(),
                remote_oid: remote,
            },
            // 远端提交是本地提交的祖先：快进。
            RefUpdate {
                local_ref: "refs/heads/topic".into(),
                local_oid: local,
                remote_ref: "refs/heads/topic".into(),
                remote_oid: base,
            },
        ];

        let preview = build_terminal_preview(&root, &args, &updates).expect("preview should build");
        assert!(preview.refs[0].rewrites_history);
        assert!(!preview.refs[1].rewrites_history);
    }

    #[test]
    fn illegal_committer_email_fails_closed_instead_of_being_unbound() {
        let (config, _repo) = config_bound_to("Ada Lovelace", "ada@example.com");
        let one = |value: &str| vec![value.to_string()];

        // 形状合法且已登记 → Known；形状合法但未登记 → Unbound。
        assert!(matches!(
            identity_state_for_emails(&config, &one("ada@example.com")),
            IdentityState::Known(_)
        ));
        assert_eq!(
            identity_state_for_emails(&config, &one("stranger@example.com")),
            IdentityState::Unbound
        );

        // 形状非法：绝不能落到 Unbound，否则仓库开关关闭时会被直接放行。
        for rejected in [
            "adaexample.com",
            "@example.com",
            "ada@",
            "ada\u{1}@example.com",
            "ada b@example.com",
        ] {
            assert_eq!(
                identity_state_for_emails(&config, &one(rejected)),
                IdentityState::Unresolved,
                "非法邮箱 {rejected:?} 必须按「无法判断」处理"
            );
        }

        // 多个不一致的邮箱同样 fail-closed；纯删除（没有待推送提交）才按 Unbound。
        assert_eq!(
            identity_state_for_emails(
                &config,
                &[
                    "ada@example.com".to_string(),
                    "stranger@example.com".to_string()
                ]
            ),
            IdentityState::Unresolved
        );
        assert_eq!(
            identity_state_for_emails(&config, &[]),
            IdentityState::Unbound
        );

        // 反向验证：这条 Unresolved 在「保护已关闭 + 未登记仓库默认放行」下仍要求确认。
        let updates = [RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: OID_A.into(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: OID_B.into(),
        }];
        let input = PolicyInput {
            emergency_disabled: false,
            updates: &updates,
            rewrites: &[RewriteState::FastForward],
            repository_record: Some("repo-1"),
            repository_protection: Some(false),
            unregistered_default: Decision::Allow,
            remote: RemoteState::Valid,
            identity: identity_state_for_emails(&config, &one("adaexample.com")),
            denied_identity_ids: &[],
            branch_rules: &[],
        };
        let result = evaluate_push(&input).expect("策略应能给出结论");
        assert_eq!(result.decision, Decision::RequireConfirmation);
        assert_eq!(result.reason_code, policy_reason::IDENTITY_UNRESOLVED);
    }

    /// 构造一份「仓库显式绑定到某个提交身份」的配置（只内存里，不落盘）。
    fn config_bound_to(name: &str, email: &str) -> (AppConfig, RepoConfig) {
        let mut config = AppConfig::default();
        let identity_id = Uuid::new_v4().to_string();
        gitguard_config::add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            name.to_string(),
            email.to_string(),
            1,
        );
        let repository_id = Uuid::new_v4().to_string();
        gitguard_config::add_or_update_repo(
            &mut config,
            "/repos/a".into(),
            repository_id.clone(),
            true,
        );
        gitguard_config::set_repo_binding(
            &mut config,
            &repository_id,
            gitguard_config::BindingMode::Explicit,
            Some(&identity_id),
        )
        .expect("bind");
        let repo = gitguard_config::find_repo(&config, "/repos/a")
            .expect("repo")
            .clone();
        (config, repo)
    }

    /// 建一个临时仓库，`user.email` 固定为 gitguard@example.invalid。
    fn identity_repo(root: &Path) -> PathBuf {
        let work = root.join("repo");
        fs::create_dir(&work).expect("create repository directory");
        git(&work, &["init", "-b", "main"]);
        git(&work, &["config", "user.name", "GitGuard Test"]);
        git(&work, &["config", "user.email", "gitguard@example.invalid"]);
        work
    }

    #[test]
    fn identity_config_warning_names_the_mismatch_and_writes_nothing() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let work = identity_repo(temp.path());
        let (config, repo) = config_bound_to("Ada Lovelace", "ada@example.com");

        let mut stderr = Vec::new();
        report_identity_config_warnings(&mut stderr, &config, Some(&repo), &work);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(
            text.contains("[identity_config_mismatch]"),
            "绑定身份与 Git 实际不一致时应给出稳定码: {text}"
        );
        assert_eq!(text.lines().count(), 1, "只多一行警告: {text}");
        // 只读诊断：绝不代用户写 Git 配置。
        let email = String::from_utf8(try_git(&work, &["config", "--local", "user.email"]).stdout)
            .expect("UTF-8 email");
        assert_eq!(email.trim(), "gitguard@example.invalid");
    }

    #[test]
    fn identity_config_warning_is_silent_when_the_binding_matches() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let work = identity_repo(temp.path());
        // 邮箱大小写不敏感：归一化后一致就不应该抹黑。
        let (config, repo) = config_bound_to("GitGuard Test", "GITGUARD@example.invalid");

        let mut stderr = Vec::new();
        report_identity_config_warnings(&mut stderr, &config, Some(&repo), &work);
        assert!(
            String::from_utf8_lossy(&stderr).is_empty(),
            "一致时不应输出警告"
        );
    }

    #[test]
    fn identity_config_read_failure_warns_unresolved_not_healthy() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let (config, repo) = config_bound_to("Ada Lovelace", "ada@example.com");
        // 目录不存在：Git 进程根本跑不起来，只能报「无法判断」，绝不报「正常」。
        // 这里不用「非仓库目录」做失败场景：`git config` 在仓库外仍会读到
        // global 层并成功返回，那属于“读到了”而不是“读不到”。
        let missing = temp.path().join("not-created");
        let mut stderr = Vec::new();
        report_identity_config_warnings(&mut stderr, &config, Some(&repo), &missing);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(
            text.contains("[identity_config_unresolved]"),
            "读不到时应按无法判断处理: {text}"
        );
        assert!(!text.contains("aligned"), "不能把读失败当成正常: {text}");
    }

    #[test]
    fn an_unbound_repository_produces_no_identity_warning() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let work = identity_repo(temp.path());
        let mut config = AppConfig::default();
        gitguard_config::add_or_update_repo(
            &mut config,
            "/repos/a".into(),
            Uuid::new_v4().to_string(),
            true,
        );
        let repo = config.repositories[0].clone();

        let mut stderr = Vec::new();
        report_identity_config_warnings(&mut stderr, &config, Some(&repo), &work);
        assert!(
            String::from_utf8_lossy(&stderr).is_empty(),
            "未绑定时不应输出任何警告"
        );
    }

    #[test]
    fn rejection_outcomes_keep_their_exit_codes() {
        for (outcome, expected) in [
            (Outcome::Reject(CliExitCode::Denied), 1),
            (Outcome::Reject(CliExitCode::ConfirmationRequired), 2),
        ] {
            assert_eq!(finish(Ok(outcome), &mut Vec::new()), expected);
        }
    }
}
