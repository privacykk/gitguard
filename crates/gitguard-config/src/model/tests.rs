use std::fs;

use super::*;
use crate::repository::add_or_update_repo;
use crate::store::{load_config_from, save_config_to};
use crate::test_support::{new_id, temp_config_path, tempdir};

#[test]
fn default_config_has_expected_values() {
    let config = AppConfig::default();
    assert_eq!(config.schema_version, SCHEMA_VERSION);
    // 未登记的仓库默认不受保护：默认拦截会让刚装好的工具立刻卡住所有 push。
    assert!(
        !config
            .global
            .require_confirmation_for_unregistered_repositories
    );
    assert_eq!(config.global.confirmation_timeout_seconds, 180);
    assert!(config.repositories.is_empty());
}

#[test]
fn legacy_default_push_confirmation_key_is_still_readable() {
    // 字段改名前写出的配置仍含 `default_push_confirmation`；读不出来会让
    // 升级后的每一次 push 都因「配置无法解析」被拒绝。
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"default_push_confirmation":true,"confirmation_timeout_seconds":90},"repositories":[]}"#,
        )
        .expect("write legacy config");

    let config = load_config_from(&path).expect("legacy config should load");
    assert!(
        config
            .global
            .require_confirmation_for_unregistered_repositories
    );
    assert_eq!(config.global.confirmation_timeout_seconds, 90);

    // 重新保存后应写成新键，旧键不再出现。
    save_config_to(&config, &path).expect("save config");
    let saved = fs::read_to_string(&path).expect("read saved config");
    assert!(saved.contains("require_confirmation_for_unregistered_repositories"));
    assert!(!saved.contains("default_push_confirmation"));
}

#[test]
fn hooks_status_serializes_as_plain_strings() {
    // JSON 里必须是可读的字符串，方便人工排查配置文件。
    let json = serde_json::to_string(&HookStatus::Modified).expect("status should serialize");
    assert_eq!(json, "\"Modified\"");
    let restored: HookStatus = serde_json::from_str(&json).expect("status should deserialize back");
    assert_eq!(restored, HookStatus::Modified);
}

#[test]
fn config_round_trips_through_json() {
    let mut config = AppConfig {
        global: GlobalConfig {
            confirmation_timeout_seconds: 60,
            ..GlobalConfig::default()
        },
        ..AppConfig::default()
    };
    add_or_update_repo(&mut config, "/Users/dev/project".into(), new_id(), false);

    let json = serde_json::to_string(&config).expect("config should serialize");
    let restored: AppConfig = serde_json::from_str(&json).expect("json should deserialize");

    assert_eq!(restored, config);
}
