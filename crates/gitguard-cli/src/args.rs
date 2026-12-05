//! `hook pre-push` 的命令行参数解析。
//!
//! 只做形状校验：固定子命令 `hook pre-push`、可选的 `--policy` / `--repository-id`，
//! 以及 Git 追加的 `<remote-name> <remote-url>`。这里不执行 URL 里的内容，
//! 也不读配置或环境。

use gitguard_core::GitGuardError;
use gitguard_policy::PrototypePolicy;
use uuid::Uuid;

/// 解析后的 `hook pre-push` 参数。
pub(crate) struct HookArgs {
    /// `Some` 表示 Week 1 原型调试模式（不走配置与 IPC）。
    pub(crate) policy: Option<PrototypePolicy>,
    /// Hook 脚本写入的仓库 id；旧版脚本没有这个参数。
    pub(crate) repository_id: Option<String>,
    /// Git 传入的 remote 名称；原型模式下可以不传。
    pub(crate) remote_name: Option<String>,
    /// Git 传入的 remote URL；只用于展示。
    pub(crate) remote_url: Option<String>,
}

/// 校验并解析命令行参数。
///
/// - `args` 包含程序名本身（argv[0]），所以先 `skip(1)`；
/// - 固定前缀是 `hook pre-push`，其后可选 `--policy <值>` 与 `--repository-id <uuid>`；
/// - Git 调用 Hook 时会额外追加 `<remote-name> <remote-url>`，这里只接受
///   「两个都有或都没有」，且只做校验，不会执行 URL 里的内容；
/// - 真实模式（不带 `--policy`）必须拿到 Git 传入的 remote 信息，
///   否则无法让用户在确认界面上看清目标，直接按用法错误处理。
pub(crate) fn parse_args<I, S>(args: I) -> gitguard_core::Result<HookArgs>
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

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use gitguard_core::{CliExitCode, GitGuardError};

    use super::parse_args;
    use crate::run;
    use crate::test_support::{args, ordinary_update};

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
}
