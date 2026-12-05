//! 仓库登记、保护开关、超时与 CLI 二进制校验。

use super::*;

#[test]
fn add_repository_installs_a_hook_and_persists_the_entry() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    assert_eq!(view.hook_status, HookStatus::Healthy);
    assert!(view.push_confirmation_enabled);
    assert_eq!(
        Path::new(&view.canonical_path),
        repo.root.canonicalize().expect("canonicalize repository")
    );

    let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
        .expect("saved config should load");
    assert_eq!(persisted.repositories.len(), 1);
    assert_eq!(
        persisted.repositories[0].canonical_path,
        view.canonical_path
    );
}

#[test]
fn add_repository_records_the_remote_snapshot_without_a_manual_sync() {
    // 回归：新登记的仓库必须自带 remote 快照，否则策略层的 `remote_invalid`
    // 在这一层永远不会触发（空快照被当成「没有可比较的记录」直接放行）。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(
        &repo.root,
        &["remote", "add", "origin", "https://example.com/a.git"],
    );
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    assert_eq!(view.remotes.len(), 1, "登记时就应该拿到快照");
    assert_eq!(view.remotes[0].name, "origin");

    let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
        .expect("saved config should load");
    assert_eq!(persisted.repositories[0].remotes.len(), 1);

    // 没有 remote 的仓库（上面那些用例的 TestRepo）不能因此登记失败，
    // 快照保持为空，界面按「还没有快照」展示。
    let bare = TestRepo::new();
    let bare_view = state
        .add_repository(&bare.root, &cli, true)
        .expect("repository without remotes should still be registrable");
    assert!(bare_view.remotes.is_empty());
}

#[test]
fn adding_a_registered_repository_keeps_its_switch_and_id() {
    // 回归：升级后按 README 重新添加已登记仓库，只应刷新 Hook 脚本；
    // 表单默认不勾选，但重新添加不得把已经开着的保护静默关掉。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    let first = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    let second = state
        .add_repository(&repo.root, &cli, false)
        .expect("repository should be re-added");

    assert!(second.push_confirmation_enabled, "重新添加不得关闭保护");
    assert_eq!(
        second.repository_id, first.repository_id,
        "同一仓库的记录 id 必须保持稳定"
    );

    // Hook 脚本里的 id 必须与记录一致，否则 CLI 会把它当成记录丢失。
    let script = fs::read_to_string(
        gitguard_hook::hook_paths(&repo.root)
            .expect("resolve hook paths")
            .hook,
    )
    .expect("read installed hook");
    assert!(
        script.contains(&first.repository_id),
        "Hook 必须携带登记记录的 id"
    );
}

#[test]
fn add_repository_reports_not_a_repository_for_plain_directories() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    let error = state
        .add_repository(temp.path(), &cli, true)
        .expect_err("a plain directory is not a repository");
    assert_eq!(error.code, ERROR_NOT_A_REPOSITORY);
}

#[test]
fn removing_a_repository_uninstalls_the_hook_and_drops_the_record() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    let paths = gitguard_hook::hook_paths(&repo.root).expect("resolve hook paths");
    assert!(paths.hook.exists(), "登记后 Hook 应已写入");

    state
        .remove_repository(&view.repository_id)
        .expect("repository should be removed");

    assert!(!paths.hook.exists(), "卸载后 Hook 文件必须消失");
    assert!(!paths.backup.exists(), "用户原本没有 Hook，不应留下备份");
    assert!(
        state.settings().repositories.is_empty(),
        "内存里的登记记录必须一并移除"
    );
    let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
        .expect("saved config should load");
    assert!(
        persisted.repositories.is_empty(),
        "落盘后的配置也不能再有这条记录"
    );

    // 审计里应留下「安装 → 卸载」两条配置事件，且都指向同一条记录。
    let tail = gitguard_audit::read_events_from(&state.audit_path, 50).expect("read audit log");
    let actions: Vec<&str> = tail
        .config_events
        .iter()
        .map(|event| event.action.as_str())
        .collect();
    assert_eq!(actions, vec!["hook_installed", "hook_removed"]);
    for event in &tail.config_events {
        assert_eq!(event.result_code, "ok");
        assert_eq!(
            event.target_id.as_deref(),
            Some(view.repository_id.as_str())
        );
        assert_eq!(
            event.repository_id.as_deref(),
            Some(view.repository_id.as_str())
        );
        assert_eq!(
            event.target_label.as_deref(),
            Some(view.canonical_path.as_str())
        );
    }

    // 已经移除的记录不能重复「成功」。
    assert!(matches!(
        state.remove_repository(&view.repository_id),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
    let tail = gitguard_audit::read_events_from(&state.audit_path, 50).expect("read audit log");
    assert_eq!(tail.config_events.len(), 2, "失败的移除不得写审计事件");
}

#[test]
fn removing_a_repository_restores_the_users_own_hook() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let paths = gitguard_hook::hook_paths(&repo.root).expect("resolve hook paths");
    fs::create_dir_all(&paths.hooks_dir).expect("create hook directory");
    fs::write(&paths.hook, "#!/bin/sh\necho user hook\n").expect("write user hook");

    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    state
        .remove_repository(&view.repository_id)
        .expect("repository should be removed");

    // 卸载走的是 uninstall_hook：用户原本的 Hook 被还原，而不是被删掉。
    let restored = fs::read_to_string(&paths.hook).expect("read restored hook");
    assert!(restored.contains("echo user hook"), "{restored}");
    assert!(!paths.backup.exists(), "还原后不应残留备份");
}

#[test]
fn a_foreign_hook_blocks_removal_and_keeps_the_record() {
    // 卸载失败绝不能静默删掉配置记录：用户会同时失去登记与「这里还有别的 Hook」这条线索。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    let paths = gitguard_hook::hook_paths(&repo.root).expect("resolve hook paths");
    fs::write(&paths.hook, "#!/bin/sh\necho replaced by another tool\n")
        .expect("replace the hook with foreign content");

    let error = state
        .remove_repository(&view.repository_id)
        .expect_err("a foreign hook must not be removed");
    assert_eq!(error.code, ERROR_HOOK_UNINSTALL_FAILED);

    let content = fs::read_to_string(&paths.hook).expect("read the foreign hook");
    assert!(content.contains("replaced by another tool"), "{content}");
    assert_eq!(
        state.settings().repositories.len(),
        1,
        "卸载失败必须保留内存里的记录"
    );
    let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
        .expect("saved config should load");
    assert_eq!(
        persisted.repositories.len(),
        1,
        "卸载失败必须保留落盘后的记录"
    );

    // 失败的命令不写审计：只有登记时的那条 hook_installed。
    let tail = gitguard_audit::read_events_from(&state.audit_path, 50).expect("read audit log");
    let actions: Vec<&str> = tail
        .config_events
        .iter()
        .map(|event| event.action.as_str())
        .collect();
    assert_eq!(actions, vec!["hook_installed"]);
}

#[test]
fn removing_an_unknown_repository_is_rejected() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);

    assert!(matches!(
        state.remove_repository("missing-id"),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
}

#[test]
fn protection_and_timeout_changes_are_persisted() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    state
        .set_protection(&view.repository_id, false)
        .expect("disable protection");
    state.set_timeout(42).expect("set timeout");

    let settings = state.settings();
    assert!(!settings.repositories[0].push_confirmation_enabled);
    assert_eq!(settings.global.confirmation_timeout_seconds, 42);
}

#[test]
fn timeout_must_stay_within_the_allowed_range() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);

    for seconds in [0, MAX_TIMEOUT_SECONDS + 1] {
        assert!(matches!(
            state.set_timeout(seconds),
            Err(error) if error.code == ERROR_INVALID_TIMEOUT
        ));
    }
    state
        .set_timeout(MIN_TIMEOUT_SECONDS)
        .expect("minimum is allowed");
}

#[test]
fn unregistered_setting_and_add_time_switch_are_persisted() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    state
        .set_unregistered_protection(true)
        .expect("change the unregistered setting");
    // 添加时就关闭保护：全局开关不参与，只看该仓库自己的开关。
    let view = state
        .add_repository(&repo.root, &cli, false)
        .expect("repository should be added");

    assert!(!view.push_confirmation_enabled);
    let settings = state.settings();
    assert!(
        settings
            .global
            .require_confirmation_for_unregistered_repositories
    );
    assert!(!settings.repositories[0].push_confirmation_enabled);

    // 落盘后重新加载仍然一致，避免只改了内存。
    let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
        .expect("saved config should load");
    assert!(
        persisted
            .global
            .require_confirmation_for_unregistered_repositories
    );
    assert!(!persisted.repositories[0].push_confirmation_enabled);
}

#[test]
fn relative_repository_paths_are_rejected() {
    let error = resolve_repository_path("relative/repository")
        .expect_err("a relative path must be rejected");
    assert_eq!(error.code, ERROR_PATH_NOT_ABSOLUTE);

    let missing = tempfile::tempdir()
        .expect("create temporary directory")
        .path()
        .join("not-a-repository");
    let error = resolve_repository_path(&missing.to_string_lossy())
        .expect_err("a missing directory must be rejected");
    assert_eq!(error.code, ERROR_NOT_A_REPOSITORY);
}

#[test]
fn unknown_repository_ids_are_rejected() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);

    assert!(matches!(
        state.set_protection("missing-id", true),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
}

#[cfg(unix)]
#[test]
fn a_non_executable_cli_candidate_is_rejected() {
    // BUG-24：`GITGUARD_CLI_PATH` 指向普通文本文件时不能写进 Hook 脚本。
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("create temporary directory");
    let plain = temp.path().join("gitguard");
    fs::write(&plain, "not a binary\n").expect("write a plain file");
    let error = resolve_cli_binary_from(Some(plain))
        .expect_err("a plain text file must not be used as the CLI");
    assert_eq!(error.code, ERROR_CLI_NOT_FOUND);

    let relative = resolve_cli_binary_from(Some(PathBuf::from("relative/gitguard")))
        .expect_err("a relative path must not be used as the CLI");
    assert_eq!(relative.code, ERROR_CLI_NOT_FOUND);

    // 有可执行位才接受：这正是 Hook 能真正跑起来的必要条件。
    let executable = temp.path().join("gitguard-executable");
    fs::write(&executable, "#!/bin/sh\n").expect("write an executable file");
    let mut permissions = fs::metadata(&executable)
        .expect("read the executable metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("mark the file executable");
    assert_eq!(
        resolve_cli_binary_from(Some(executable.clone())).expect("executable is accepted"),
        executable
    );
}
