//! 收集策略输入，并做只读的身份配置诊断。
//!
//! 这里只把「本次 push 的事实」折算成 [`gitguard_policy`] 的输入类型
//! （改写、remote 快照、身份）并读取 Git；判定本身仍由 `evaluate_push` 负责。
//! 身份诊断只往 `stderr` 写一行，不参与决策、不改退出码。

use std::io::Write;
use std::path::Path;

use gitguard_config::{AppConfig, IdentityConfigStatus, RepoConfig};
use gitguard_core::RefUpdate;
use gitguard_policy::{IdentityState, RemoteState, RewriteState};

use crate::outcome::report;

/// 把单条 ref 更新折算为策略层的改写结论。
///
/// 删除远端 ref 单独返回 [`RewriteState::Deletion`]（不丢弃已有提交，但也不是快进），
/// 由策略层的分支规则与开关档裁决；`gitguard_git::rewrites_remote_history` 把
/// 「无法判断」也归为 `true`（fail-closed），这里映射为 [`RewriteState::Rewrites`]。
pub(crate) fn rewrite_state(repo_path: &Path, update: &RefUpdate) -> RewriteState {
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
/// 比较对象是**本次推送的真实目的地**：`git remote get-url --push` 只回读一个地址，
/// 而同一个 remote 可以配置多个 `pushurl`，Git 会为每个地址各跑一次 Hook。因此除了
/// 配置侧回读的地址，`hook_remote_url`（Git 传给 Hook 的 URL）也要与快照比对，任一
/// 不一致都按 [`RemoteState::UrlChanged`] 处理。
///
/// 未命中登记记录、或登记过但从未同步过快照时，沿用现有契约按 [`RemoteState::Valid`]
/// 处理（不会因此把高风险改写放过去——那在第 4~5 层仍会被挡），但这一让步必须在
/// SECURITY 的「已知削弱点」里登记：没同步过快照的仓库不触发 `remote_invalid`。
/// 只有确实记录了快照时，才比较名称与 URL；读不到或不一致一律 fail-closed。
pub(crate) fn remote_state(
    repo: Option<&RepoConfig>,
    repo_path: &Path,
    remote_name: &str,
    hook_remote_url: Option<&str>,
) -> RemoteState {
    let snapshot = match repo {
        Some(repo) if !repo.remotes.is_empty() => &repo.remotes,
        _ => return RemoteState::Valid,
    };
    if remote_name.is_empty() {
        return RemoteState::Unknown;
    }
    let record = snapshot.iter().find(|record| record.name == remote_name);
    match gitguard_git::push_url(repo_path, remote_name) {
        Ok(Some(url)) => {
            let Some(record) = record else {
                // 推送到一个未登记过快照的 remote：无法用旧记录背书，按失效处理。
                return RemoteState::NameMissing;
            };
            if !gitguard_config::remote_urls_match(&record.url, &url) {
                return RemoteState::UrlChanged;
            }
            // 多 pushurl：配置侧只回读第一个地址，Hook 里的 URL 才是本次真实目的地。
            // 第二个及之后的地址没有被快照背书，必须强制确认（旧 Hook 不传 URL 时跳过）。
            match hook_remote_url {
                Some(hook_url)
                    if !hook_url.is_empty()
                        && !gitguard_config::remote_urls_match(&record.url, hook_url) =>
                {
                    RemoteState::UrlChanged
                }
                _ => RemoteState::Valid,
            }
        }
        // Git 读不到该 remote（异常时序）：按无法判断处理。
        Ok(None) => RemoteState::Unknown,
        Err(_) => RemoteState::Unknown,
    }
}

/// 用待推送提交的 committer email 判定身份。
pub(crate) fn identity_state(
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
pub(crate) fn report_identity_config_warnings<W: Write>(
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

#[cfg(test)]
mod tests {
    use std::fs;

    use gitguard_config::{AppConfig, BindingMode, HookStatus, RemoteRecord, RepoConfig};
    use gitguard_core::{Decision, RefUpdate};
    use gitguard_policy::{
        evaluate_push, policy_reason, IdentityState, PolicyInput, RemoteState, RewriteState,
    };
    use uuid::Uuid;

    use super::{identity_state_for_emails, remote_state, report_identity_config_warnings};
    use crate::test_support::{config_bound_to, git, identity_repo, try_git, OID_A, OID_B};

    /// 同一个 remote 配多个 `pushurl` 时，Hook 里的 URL 才是本次真实目的地：
    /// `get-url --push` 只回读第一个，第二个地址不能被快照背书。
    #[test]
    fn a_second_pushurl_is_not_covered_by_the_snapshot() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let work = temp.path().join("repo");
        fs::create_dir(&work).expect("create repository directory");
        git(&work, &["init", "-b", "main"]);

        let first = temp.path().join("first.git");
        let second = temp.path().join("second.git");
        for bare in [&first, &second] {
            let bare = bare.to_str().expect("UTF-8 bare path");
            git(temp.path(), &["init", "--bare", bare]);
        }
        let first_url = first.to_str().expect("UTF-8 first path");
        let second_url = second.to_str().expect("UTF-8 second path");
        git(&work, &["remote", "add", "origin", first_url]);
        git(
            &work,
            &["remote", "set-url", "--add", "--push", "origin", first_url],
        );
        git(
            &work,
            &["remote", "set-url", "--add", "--push", "origin", second_url],
        );

        let repo = RepoConfig {
            repository_id: "00000000-0000-4000-8000-000000000000".to_string(),
            canonical_path: work.to_str().expect("UTF-8 work path").to_string(),
            push_confirmation_enabled: false,
            hook_status: HookStatus::Unknown,
            bound_identity_id: None,
            binding_mode: BindingMode::Inherit,
            branch_rules: Vec::new(),
            remotes: vec![RemoteRecord {
                name: "origin".to_string(),
                url: first_url.to_string(),
                fetch_url: None,
            }],
        };

        // 第一个 pushurl 与快照一致；第二个地址与快照不一致，必须按地址变化处理。
        assert_eq!(
            remote_state(Some(&repo), &work, "origin", Some(first_url)),
            RemoteState::Valid
        );
        assert_eq!(
            remote_state(Some(&repo), &work, "origin", Some(second_url)),
            RemoteState::UrlChanged
        );
        // 旧 Hook 不传 URL、或传空串时沿用配置侧比较，既有行为不变。
        assert_eq!(
            remote_state(Some(&repo), &work, "origin", None),
            RemoteState::Valid
        );
        assert_eq!(
            remote_state(Some(&repo), &work, "origin", Some("")),
            RemoteState::Valid
        );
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
}
