//! 一次执行的完整流程：解析参数 → 读完 stdin → 解析 ref → 策略或确认。
//!
//! 确认通道的选择完全依靠「能不能打开控制终端」：
//! - 终端里执行 `git push`：进程有控制终端，直接在终端展示并确认；
//! - SourceTree / VS Code / CI：没有控制终端，降级到桌面端确认。
//!
//! 任何一步失败——读配置、解析仓库、列提交、连不上桌面端、超时、响应非法——
//! 都会向上返回错误并由 `crate::outcome::finish` 转成非零退出码，绝不静默放行。

use std::io::{Read, Write};
use std::time::Duration;

use gitguard_audit::{reason, AuditChannel, AuditEventKind, AuditResult};
use gitguard_config::RepositoryMatch;
use gitguard_core::{
    CliExitCode, ConfirmationDecision, Decision, GitGuardError, PushConfirmationRequest, RefUpdate,
};
use gitguard_policy::{
    evaluate, evaluate_push, policy_reason, BranchRule, PolicyInput, RewriteState,
};

use crate::args::{parse_args, HookArgs};
use crate::audit::{now_epoch_secs, reason_for_error, AuditTrail};
use crate::input::{parse_hook_input, read_hook_stdin};
use crate::outcome::{report, Outcome};
use crate::policy_input::{
    identity_state, remote_state, report_identity_config_warnings, rewrite_state,
};
use crate::preview::{build_terminal_preview, path_to_key};
use crate::terminal;

/// 确认超时至少留 1 秒：配置里写 0 时仍给桌面端一个响应机会，
/// 超时只会导致 fail-closed，但把 0 直接交给 socket API 会变成参数错误。
const MIN_CONFIRMATION_TIMEOUT_SECS: u64 = 1;

/// 一次完整处理：解析参数 → 读完 stdin → 解析 ref → 走原型策略或确认流程。
pub(crate) fn execute<I, S, R, W>(
    args: I,
    input: &mut R,
    stderr: &mut W,
) -> gitguard_core::Result<Outcome>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    R: Read,
    W: Write,
{
    let args = parse_args(args)?;
    let raw_input = read_hook_stdin(input)?;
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
/// 都会向上返回错误并由 `crate::run` 转成非零退出码，绝不静默放行。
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
    let remote = remote_state(repo, &repo_path, remote_name, args.remote_url.as_deref());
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
            || match build_terminal_preview(&repo_path, args, updates, &rewrites) {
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
        // 取消与超时是用户的明确决定，按拒绝（1）处理。`Error` 不同：它表示桌面端
        // 无法完成这次确认（列不出提交、或确认时重新校验 ref 失败）。这类失败与
        // 终端通道的预览失败同属「GitGuard 自己的预览/执行链路无法完成」，
        // 统一映射为内部错误（6），两条确认通道因此给出同一个稳定码。
        ConfirmationDecision::Error => {
            audit.record(
                stderr,
                AuditEventKind::Failure,
                AuditResult::Rejected,
                reason::CONFIRMATION_FAILED,
                Some(&request_id),
                AuditChannel::Desktop,
            );
            Ok(Outcome::Reject(CliExitCode::InternalError))
        }
    }
}
