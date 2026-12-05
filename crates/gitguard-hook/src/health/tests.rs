use std::fs;

use gitguard_config::HookStatus;
use gitguard_core::GitGuardError;

use super::*;

use crate::install::{install_hook, uninstall_hook};
use crate::script::{HOOK_MARKER, HOOK_VERSION, HOOK_VERSION_PREFIX, REPOSITORY_ID_ARG};
use crate::test_support::{legacy_gitguard_hook, sample_binary, sample_repository_id, TestRepo};

#[test]
fn health_distinguishes_missing_healthy_modified_and_conflict() {
    let repo = TestRepo::new();
    assert_eq!(check_hook_health(&repo.root), HookStatus::Missing);

    // 用户自己的 Hook，且没有备份：冲突。
    repo.write_foreign_hook("#!/bin/sh\nexit 0\n");
    assert_eq!(check_hook_health(&repo.root), HookStatus::Conflict);

    // 有备份但当前 Hook 不是 GitGuard 写的：视为被修改过。
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");
    let paths = repo.paths();
    fs::write(&paths.hook, "#!/bin/sh\nexit 0\n").expect("rewrite hook");
    assert_eq!(check_hook_health(&repo.root), HookStatus::Modified);

    // 非 Git 仓库无法解析 Hook 目录：只能是 Unknown。
    let temp = tempfile::tempdir().expect("create temporary directory");
    assert_eq!(check_hook_health(temp.path()), HookStatus::Unknown);
}

#[test]
fn health_flags_legacy_hook_without_version_marker_as_outdated() {
    let repo = TestRepo::new();
    repo.write_foreign_hook(&legacy_gitguard_hook());
    assert_eq!(check_hook_health(&repo.root), HookStatus::Outdated);
}

#[test]
fn health_flags_older_version_as_outdated() {
    let repo = TestRepo::new();
    let older = format!("{HOOK_VERSION_PREFIX} {}", HOOK_VERSION - 1);
    repo.write_foreign_hook(&format!(
        "#!/bin/sh\n{HOOK_MARKER}\n{older}\nexec '{}' hook pre-push {REPOSITORY_ID_ARG} '{}' \"$@\"\n",
        sample_binary().display(),
        sample_repository_id()
    ));
    assert_eq!(check_hook_health(&repo.root), HookStatus::Outdated);
}

#[test]
fn health_flags_marker_with_gutted_cli_call_as_modified() {
    // 安全关键：保留标记行却删掉 CLI 调用（放行任意推送的篡改），不得再判 Healthy。
    let repo = TestRepo::new();
    repo.write_foreign_hook(&format!(
        "#!/bin/sh\n{HOOK_MARKER}\n{HOOK_VERSION_PREFIX} {HOOK_VERSION}\nexit 0\n"
    ));
    assert_eq!(check_hook_health(&repo.root), HookStatus::Modified);
}

#[test]
fn health_rejects_a_comment_line_that_mimics_the_cli_call() {
    // 回归：`# ... hook pre-push --repository-id ...` 这种说明文字曾让整份脚本
    // 通过内容级校验，篡改检测被绕过。
    let repo = TestRepo::new();
    repo.write_foreign_hook(&format!(
        "#!/bin/sh\n{HOOK_MARKER}\n{HOOK_VERSION_PREFIX} {HOOK_VERSION}\n\
         # exec '{}' hook pre-push {REPOSITORY_ID_ARG} '{}' \"$@\"\nexit 0\n",
        sample_binary().display(),
        sample_repository_id()
    ));

    assert_eq!(check_hook_health(&repo.root), HookStatus::Modified);
    assert!(matches!(
        uninstall_hook(&repo.root),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn health_ignores_a_forged_version_line_placed_before_the_marker() {
    // 版本行必须紧跟标记行；前置一行「更高版本」的说明不得把旧脚本抬成 Healthy。
    let repo = TestRepo::new();
    repo.write_foreign_hook(&format!(
        "#!/bin/sh\n{HOOK_VERSION_PREFIX} 999\n{HOOK_MARKER}\n{HOOK_VERSION_PREFIX} {}\n\
         exec '{}' hook pre-push {REPOSITORY_ID_ARG} '{}' \"$@\"\n",
        HOOK_VERSION - 1,
        sample_binary().display(),
        sample_repository_id()
    ));

    assert_eq!(check_hook_health(&repo.root), HookStatus::Outdated);
}
