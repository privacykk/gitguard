//! 设置视图与配置损坏时的 fail-closed 行为。

use super::*;

#[test]
fn state_starts_with_defaults_when_no_config_file_exists() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let settings = state.settings();

    // 未登记的仓库默认不拦截。
    assert!(
        !settings
            .global
            .require_confirmation_for_unregistered_repositories
    );
    assert_eq!(settings.global.confirmation_timeout_seconds, 180);
    assert!(settings.repositories.is_empty());
    assert!(settings.config_error.is_none());
    assert!(settings.ipc_error.is_none());
    assert!(
        settings.config_path.ends_with("config.json"),
        "设置页需要展示实际使用的配置文件路径"
    );
}

#[test]
fn settings_view_exposes_the_config_path_in_camel_case() {
    // 前端按 camelCase 校验 `configPath`；字段名不一致会让设置页整体不可用。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let json = serde_json::to_value(state.settings()).expect("settings should serialize");

    assert_eq!(
        json["configPath"].as_str(),
        Some(state.config_path.to_string_lossy().as_ref())
    );
    assert!(
        json.get("config_path").is_none(),
        "前端不认 snake_case 字段名"
    );
}

#[test]
fn a_corrupt_config_file_is_reported_and_never_overwritten() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, b"{ not json }").expect("write corrupt config");

    let state = AppState::new(config_path.clone());
    let settings = state.settings();
    assert_eq!(settings.config_error, Some(ERROR_CONFIGURATION_UNREADABLE));

    // 读写都必须拒绝，否则会把用户可能手工可修复的文件覆盖掉。
    assert!(state.set_timeout(30).is_err());
    assert_eq!(
        fs::read(&config_path).expect("config file should be untouched"),
        b"{ not json }"
    );
}

#[test]
fn a_corrupt_config_file_is_never_reported_as_a_domain_error() {
    // BUG-09 回归：配置读取失败时写盘必须一律返回 `configuration_write_failed`，
    // 不能被各命令的业务码（repository_not_found / invalid_timeout / …）顶替。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, b"{ not json }").expect("write corrupt config");
    let state = AppState::new(config_path);
    let repo = TestRepo::new();
    let canonical = repo
        .root
        .canonicalize()
        .expect("canonicalize the test repository");
    // 损坏的只是磁盘文件；内存里仍有业务校验需要的记录，才能走到写盘那一步。
    {
        let mut configuration = lock(&state.configuration);
        gitguard_config::add_or_update_repo(
            &mut configuration.config,
            canonical.to_string_lossy().into_owned(),
            // Hook 里的仓库 id 必须是 UUID：否则安装 Hook 会先在写盘之前失败。
            "11111111-1111-4111-8111-111111111111".into(),
            true,
        );
        gitguard_config::add_or_update_identity(
            &mut configuration.config,
            "id-1".into(),
            "work".into(),
            "Ada".into(),
            "ada@example.com".into(),
            0,
        );
    }
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

    let codes = [
        state
            .set_protection("11111111-1111-4111-8111-111111111111", false)
            .expect_err("保护开关写盘必须失败")
            .code,
        state.set_timeout(30).expect_err("超时写盘必须失败").code,
        state
            .set_identity_denied("id-1", true)
            .expect_err("禁止清单写盘必须失败")
            .code,
        state
            .save_branch_rules(
                "11111111-1111-4111-8111-111111111111",
                vec![BranchRuleConfig {
                    pattern: "release/**".into(),
                    decision: Decision::Deny,
                }],
            )
            .expect_err("分支规则写盘必须失败")
            .code,
        state
            .add_repository(&repo.root, &cli, true)
            .expect_err("登记仓库写盘必须失败")
            .code,
        state
            .sync_remotes("11111111-1111-4111-8111-111111111111")
            .expect_err("remote 快照写盘必须失败")
            .code,
    ];
    for code in codes {
        assert_eq!(code, ERROR_CONFIGURATION_WRITE_FAILED);
    }
    // 文件保持原样，不会被默认配置覆盖。
    assert_eq!(
        fs::read_to_string(&state.config_path).expect("read the corrupt config"),
        "{ not json }"
    );
}
