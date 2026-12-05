use std::fs;

use super::*;
use crate::model::{AppConfig, GlobalConfig};
use crate::store::{load_config_from, save_config_to};
use crate::test_support::{temp_config_path, tempdir};

#[test]
fn identity_email_normalization_and_validation() {
    assert_eq!(normalize_email("  Ada@Example.COM "), "ada@example.com");
    assert!(validate_identity("Ada", "ada@example.com").is_ok());
    // 名字为空或带控制字符、邮箱缺 `@` 或以 `@` 开头/结尾都不合法。
    assert!(validate_identity("", "ada@example.com").is_err());
    assert!(validate_identity("Ada\u{1}", "ada@example.com").is_err());
    assert!(validate_identity("Ada", "adaexample.com").is_err());
    assert!(validate_identity("Ada", "@example.com").is_err());
    assert!(validate_identity("Ada", "ada@").is_err());

    // 形状口径是登记侧与 CLI 侧共用的唯一入口：两边必须对同一条邮箱给出相同结论，
    // 否则「非法邮箱→Unbound→被开关放过去」会绕过 fail-closed。
    assert!(is_valid_email(" ada@example.com "));
    assert!(!is_valid_email("adaexample.com"));
    assert!(!is_valid_email("@example.com"));
    assert!(!is_valid_email("ada@"));
    assert!(!is_valid_email(""));
    assert!(!is_valid_email("ada\u{1}@example.com"));
    assert!(!is_valid_email("ada b@example.com"));
    assert!(!is_valid_email(&format!("{}@example.com", "a".repeat(250))));
    for rejected in [
        "adaexample.com",
        "@example.com",
        "ada@",
        "ada\u{1}@example.com",
        "ada b@example.com",
    ] {
        assert!(
            validate_identity("Ada", rejected).is_err(),
            "非法邮箱 {rejected:?} 应被登记侧拦下"
        );
        assert!(
            !is_valid_email(rejected),
            "非法邮箱 {rejected:?} 形状应不合法"
        );
    }
}

#[test]
fn label_validation_rejects_control_characters() {
    assert!(validate_label("").is_ok());
    assert!(validate_label("个人开发").is_ok());
    assert!(validate_label("Ada\u{1}").is_err());
    assert!(validate_label(&"a".repeat(121)).is_err());
}

#[test]
fn label_validation_counts_characters_not_bytes() {
    // OPT-10：限长是 120 个字符。按字节算时一个汉字占 3 字节，40 个汉字
    // （120 字节）就被拒绝，与 "120 characters" 的文案不符。
    assert!(validate_label(&"中".repeat(40)).is_ok());
    assert!(validate_label(&"中".repeat(41)).is_ok());
    assert!(validate_label(&"中".repeat(120)).is_ok());
    assert!(validate_label(&"中".repeat(121)).is_err());
}

#[test]
fn remote_urls_match_normalizes_trailing_and_case() {
    assert!(remote_urls_match(
        "https://Example.com/team/repo.git",
        "https://example.com/team/repo"
    ));
    assert!(remote_urls_match(
        "  git@github.com:a/b ",
        "git@GitHub.com:a/b"
    ));
    // 不同主机 / 不同路径算变了（fail-closed）。
    assert!(!remote_urls_match(
        "https://example.com/a.git",
        "https://other.com/a"
    ));
    assert!(!remote_urls_match("", "https://example.com/a"));

    // path 大小写敏感：区分大小写的服务端不能把改仓库名当成「没变」。
    assert!(!remote_urls_match(
        "https://example.com/Team/Repo",
        "https://example.com/team/repo"
    ));
    // userinfo 同样敏感：凭据里的用户名改了就是改了地址。
    assert!(!remote_urls_match(
        "https://Ada@example.com/a.git",
        "https://ada@example.com/a"
    ));
    // scheme 与 host 不区分大小写。
    assert!(remote_urls_match(
        "SSH://GITHUB.COM/a/b",
        "ssh://github.com/a/b"
    ));
    // 本地路径没有 host：逐字比较，不做任何大小写归一。
    assert!(!remote_urls_match("/srv/git/Repo.git", "/srv/git/repo"));
    assert!(remote_urls_match("/srv/git/repo", "/srv/git/repo/"));
}

#[test]
fn load_rejects_an_edited_config_with_an_illegal_branch_pattern() {
    // OPT-08：手工编辑出的非法分支模式必须在加载时如实报错，并指出具体字段。
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"branch_rules":[{"pattern":"refs/heads/{,-}","decision":"Deny"}]}],"identities":[]}"#,
        )
        .expect("write edited config");

    let error = load_config_from(&path).expect_err("非法分支模式应让加载失败");
    let message = error.to_string();
    assert!(
        message.contains("repositories[0].branch_rules[0].pattern"),
        "错误信息必须定位到具体字段，实际为：{message}"
    );

    // 同一形状但模式合法时必须照常加载（不改变合法配置的加载结果）。
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"branch_rules":[{"pattern":"refs/heads/release/*","decision":"Deny"}]}],"identities":[]}"#,
        )
        .expect("write valid config");
    let config = load_config_from(&path).expect("合法分支模式应能加载");
    assert_eq!(
        config.repositories[0].branch_rules[0].pattern,
        "refs/heads/release/*"
    );
}

#[test]
fn confirmation_timeout_must_stay_within_the_allowed_range() {
    // OPT-12：写入侧与加载侧都按 src-tauri 的 1..=3600 校验；默认值仍是 180。
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    for seconds in [
        MIN_CONFIRMATION_TIMEOUT_SECONDS,
        MAX_CONFIRMATION_TIMEOUT_SECONDS,
    ] {
        let config = AppConfig {
            global: GlobalConfig {
                confirmation_timeout_seconds: seconds,
                ..GlobalConfig::default()
            },
            ..AppConfig::default()
        };
        save_config_to(&config, &path).expect("边界值应允许写入");
        let loaded = load_config_from(&path).expect("边界值应允许加载");
        assert_eq!(loaded.global.confirmation_timeout_seconds, seconds);
    }

    for seconds in [0, MAX_CONFIRMATION_TIMEOUT_SECONDS + 1] {
        let config = AppConfig {
            global: GlobalConfig {
                confirmation_timeout_seconds: seconds,
                ..GlobalConfig::default()
            },
            ..AppConfig::default()
        };
        let error = save_config_to(&config, &path).expect_err("越界超时应拒绝写入");
        assert!(
            error
                .to_string()
                .contains("global.confirmation_timeout_seconds"),
            "错误信息必须定位到超时字段，实际为：{error}"
        );
    }

    // 手工把超时改成越界值：加载时同样拒绝，不能让 Hook 等到越界时长。
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":5000},"repositories":[],"identities":[]}"#,
        )
        .expect("write out-of-range timeout config");
    let error = load_config_from(&path).expect_err("越界超时应让加载失败");
    assert!(
        error
            .to_string()
            .contains("global.confirmation_timeout_seconds"),
        "错误信息必须定位到超时字段，实际为：{error}"
    );
}
