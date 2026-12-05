use std::path::Path;

use gitguard_core::GitGuardError;

use super::*;

use crate::health::is_cli_invocation_line;
use crate::install::install_hook;
use crate::test_support::{sample_binary, sample_repository_id, TestRepo};

#[test]
fn install_rejects_a_repository_id_that_could_escape_the_script() {
    let repo = TestRepo::new();
    for bad in [
        "",
        "not-a-uuid",
        "00000000-0000-4000-8000-00000000'; rm -rf /",
        "id\nline",
    ] {
        assert!(
            matches!(
                install_hook(&repo.root, &sample_binary(), bad),
                Err(GitGuardError::InvalidInput(_))
            ),
            "{bad:?} 不得被写进 Hook 脚本"
        );
    }
    assert!(!repo.paths().hook.exists(), "非法 id 不得写出任何 Hook");
}

#[test]
fn the_invocation_fragment_matches_the_generated_scripts() {
    assert!(CLI_INVOCATION_FRAGMENT.contains(REPOSITORY_ID_ARG));

    let plain = build_script("'/opt/gitguard/bin/gitguard'", sample_repository_id(), None)
        .expect("build the plain script");
    assert!(
        plain.lines().any(is_cli_invocation_line),
        "自己生成的脚本必须能通过内容级校验"
    );

    let chained = build_script(
        "'/opt/gitguard/bin/gitguard'",
        sample_repository_id(),
        Some(Path::new("/tmp/repo/.git/hooks/pre-push.gitguard-backup")),
    )
    .expect("build the chained script");
    assert!(
        chained.lines().any(is_cli_invocation_line),
        "链式脚本里的调用行也必须能通过内容级校验"
    );
}

#[test]
fn install_rejects_a_repository_id_that_is_not_a_uuid() {
    // 只放行 UUID 字符集不够：`----` 能通过安装侧校验，但 CLI 的 Uuid::parse_str
    // 会拒绝，结果是「安装成功、每次推送恒以退出码 3 失败」。
    let repo = TestRepo::new();
    for bad in ["----", "0000", "00000000-0000-4000-8000-00000000000z"] {
        assert!(
            matches!(
                install_hook(&repo.root, &sample_binary(), bad),
                Err(GitGuardError::InvalidInput(_))
            ),
            "{bad:?} 不是 UUID，不得被写进 Hook 脚本"
        );
    }
    assert!(!repo.paths().hook.exists(), "非法 id 不得写出任何 Hook");
}

#[test]
fn shell_quote_escapes_single_quotes_and_rejects_unsafe_paths() {
    assert_eq!(
        shell_quote(Path::new("/tmp/it's here/gitguard")).expect("quote path"),
        r"'/tmp/it'\''s here/gitguard'"
    );
    assert!(matches!(
        shell_quote(Path::new("relative/gitguard")),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        shell_quote(Path::new("/tmp/bad\npath")),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn build_script_reports_a_backup_path_it_cannot_quote() {
    // 回归：无法安全引用的备份路径曾被静默替换成 `''`，于是 Hook 里留下一条
    // 空命令，用户原本的 Hook 被悄无声息地丢掉。
    let error = build_script(
        "'/opt/gitguard/bin/gitguard'",
        sample_repository_id(),
        Some(Path::new("relative/pre-push")),
    )
    .expect_err("relative backup path must not reach the script");
    assert!(matches!(error, GitGuardError::InvalidInput(_)));
}
