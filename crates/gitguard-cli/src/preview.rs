//! 终端确认界面的预览数据。
//!
//! 这里把策略层算好的逐 ref 改写结论映射进 `terminal::Preview`，并列出每个 ref 的
//! 待推送提交；列不出提交就返回错误，而不是让用户盲签。

use std::path::Path;

use gitguard_core::{GitGuardError, RefUpdate};
use gitguard_policy::RewriteState;

use crate::args::HookArgs;
use crate::terminal;

/// 收集终端确认界面需要的数据（每个 ref 的待推送提交）。
///
/// 列不出提交就无法让用户判断「要推什么」，此时直接返回错误而不是让用户盲签。
/// `rewrites` 是策略层已经算好的逐 ref 改写结论：这里只做映射，不重跑
/// `merge-base` —— 同一个结论跑两遍既浪费一次 Git 子进程，也可能在两次执行之间
/// 拿到不一致的结果。
pub(crate) fn build_terminal_preview(
    repo_path: &Path,
    args: &HookArgs,
    updates: &[RefUpdate],
    rewrites: &[RewriteState],
) -> gitguard_core::Result<terminal::Preview> {
    let mut refs = Vec::with_capacity(updates.len());
    // 真实模式下 remote 名一定存在（`parse_args` 已校验）；原型模式不走这里。
    let remote_name = args.remote_name.as_deref().unwrap_or_default();
    for (update, rewrite) in updates.iter().zip(rewrites) {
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
            // 只影响风险提示：无法判断时策略层已按 `Rewrites` 处理，这里照搬，
            // 不改变放行结果。
            rewrites_history: matches!(rewrite, RewriteState::Rewrites),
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
pub(crate) fn path_to_key(path: &Path) -> gitguard_core::Result<&str> {
    path.to_str().ok_or_else(|| {
        GitGuardError::InvalidInput(format!(
            "repository path {} is not valid UTF-8",
            path.display()
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gitguard_core::{CliExitCode, GitGuardError, RefUpdate};
    use gitguard_policy::RewriteState;

    use super::build_terminal_preview;
    use crate::args::HookArgs;
    use crate::outcome::finish;
    use crate::policy_input::rewrite_state;
    use crate::test_support::{commit, git, identity_repo, OID_A, OID_B};

    #[test]
    fn terminal_preview_marks_non_fast_forward_updates_as_rewrites() {
        // 接线测试：build_terminal_preview 必须把策略层算好的改写结论映射进
        // rewrites_history（映射写反会让这里的断言失败），且不再自己重跑
        // `merge-base`（OPT-18）。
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
        let rewrites: Vec<RewriteState> = updates
            .iter()
            .map(|update| rewrite_state(&root, update))
            .collect();
        assert_eq!(
            rewrites,
            [RewriteState::Rewrites, RewriteState::FastForward]
        );

        let preview = build_terminal_preview(&root, &args, &updates, &rewrites)
            .expect("preview should build");
        assert!(preview.refs[0].rewrites_history);
        assert!(!preview.refs[1].rewrites_history);
    }

    #[test]
    fn commit_list_failure_maps_to_the_documented_internal_exit_code() {
        // BUG-26：终端通道「列不出提交」时 `build_terminal_preview` 返回
        // `GitGuardError::Internal`，`request_confirmation` 原样上抛，`finish`
        // 按 Internal → 6。桌面通道的 `Error` 响应（真实桌面端列不出提交时的回答）
        // 在 `git_hook.rs` 的 `desktop_error_decision_blocks_push_...` 用例里断言
        // 同一个码：两条通道对同一类故障给出一致的稳定退出码。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let root = identity_repo(temp.path());
        let args = HookArgs {
            policy: None,
            repository_id: None,
            remote_name: Some("origin".into()),
            remote_url: Some("file:///tmp/remote.git".into()),
        };
        // 形状合法但仓库里不存在的 OID：`git log <old>..<new>` 必然失败。
        let updates = [RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: OID_A.into(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: OID_B.into(),
        }];
        let rewrites: Vec<RewriteState> = updates
            .iter()
            .map(|update| rewrite_state(&root, update))
            .collect();

        let error = match build_terminal_preview(&root, &args, &updates, &rewrites) {
            Ok(_) => panic!("git log 必须失败"),
            Err(error) => error,
        };
        assert!(matches!(&error, GitGuardError::Internal(_)));

        let mut stderr = Vec::new();
        let code = finish(Err(error), &mut stderr);
        assert_eq!(code, CliExitCode::InternalError.as_i32());
        assert_eq!(code, 6, "「列不出提交」的统一退出码必须与文档码表一致");
    }
}
