use std::fs;

use crate::test_support::{git, TestRepo};

use super::*;

#[test]
fn resolves_repository_root_from_a_subdirectory() {
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let nested = repo.root.join("nested/deeper");
    fs::create_dir_all(&nested).expect("create nested directory");

    let resolved = repo_canonical_path(&nested).expect("resolve repository root");
    // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
    assert_eq!(
        resolved.canonicalize().expect("canonicalize resolved root"),
        repo.root
            .canonicalize()
            .expect("canonicalize expected root")
    );
}

#[test]
fn resolves_the_hooks_directory_inside_the_repository() {
    let repo = TestRepo::new();
    repo.commit("initial commit");

    let hooks = hooks_path(&repo.root).expect("resolve hooks path");
    assert!(hooks.is_absolute(), "Hook 目录必须是绝对路径");
    assert_eq!(
        hooks.file_name().and_then(|name| name.to_str()),
        Some("hooks")
    );
    // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
    assert!(hooks
        .canonicalize()
        .expect("canonicalize hooks path")
        .starts_with(repo.root.canonicalize().expect("canonicalize root")));
}

#[test]
fn non_repository_directory_reports_internal_error() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let error = repo_canonical_path(temp.path()).expect_err("not a git repository");
    assert!(matches!(error, GitGuardError::Internal(_)));
}

#[test]
fn hooks_path_follows_a_core_hooks_path_override() {
    // M7 边界：用户把 `core.hooksPath` 指向仓库外的目录（常见于用户级共享
    // hooks 目录）时，解析结果必须是该目录本身，而不是 `.git/hooks`。
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let shared = repo._temp.path().join("shared-hooks");
    fs::create_dir_all(&shared).expect("create shared hooks directory");
    git(
        &repo.root,
        &[
            "config",
            "core.hooksPath",
            shared.to_str().expect("UTF-8 hooks path"),
        ],
    );

    let hooks = hooks_path(&repo.root).expect("resolve hooks path");
    // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
    assert_eq!(
        hooks.canonicalize().expect("canonicalize resolved hooks"),
        shared
            .canonicalize()
            .expect("canonicalize shared directory")
    );
}

#[test]
fn linked_worktree_shares_the_common_hooks_directory() {
    // M7 边界：linked worktree 的 `--git-path hooks` 必须解析到主仓库的公共
    // hooks 目录，装一次 Hook 对所有 worktree 同时生效。
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let worktree = repo._temp.path().join("wt");
    git(&repo.root, &["worktree", "add", "../wt", "-b", "wt-branch"]);

    let main_hooks = hooks_path(&repo.root).expect("resolve main hooks path");
    let worktree_hooks = hooks_path(&worktree).expect("resolve worktree hooks path");
    // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
    assert_eq!(
        worktree_hooks
            .canonicalize()
            .expect("canonicalize worktree hooks"),
        main_hooks.canonicalize().expect("canonicalize main hooks")
    );
}

#[test]
fn repo_canonical_path_resolves_a_worktree_to_its_own_toplevel() {
    // M7 边界：worktree 下 `--show-toplevel` 返回 worktree 自己的根而非主仓库，
    // 因此 worktree 推送到未登记路径时只能落回全局默认（已验证）。
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let worktree = repo._temp.path().join("wt-top");
    git(
        &repo.root,
        &["worktree", "add", "../wt-top", "-b", "wt-top-branch"],
    );

    let resolved = repo_canonical_path(&worktree).expect("resolve worktree root");
    assert_eq!(
        resolved.canonicalize().expect("canonicalize worktree root"),
        worktree
            .canonicalize()
            .expect("canonicalize expected worktree")
    );
}
