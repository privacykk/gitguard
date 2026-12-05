use std::fs;

use super::*;
use crate::identity::{
    add_or_update_identity, set_default_identity, set_identity_status, set_repo_binding,
};
use crate::model::BindingMode;
use crate::repository::{add_or_update_repo, find_repo};
use crate::store::load_config_from;
use crate::test_support::{new_id, temp_config_path, tempdir};

#[test]
fn effective_identity_resolves_binding_modes() {
    let mut config = AppConfig::default();
    let default_id = new_id();
    let explicit_id = new_id();
    add_or_update_identity(
        &mut config,
        default_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    add_or_update_identity(
        &mut config,
        explicit_id.clone(),
        String::new(),
        "Bob".into(),
        "bob@example.com".into(),
        1,
    );
    set_default_identity(&mut config, Some(&default_id)).expect("set default");

    let inherit_repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/inherit".into(), inherit_repo_id, true);
    let explicit_repo_id = new_id();
    add_or_update_repo(
        &mut config,
        "/repos/explicit".into(),
        explicit_repo_id.clone(),
        true,
    );
    set_repo_binding(
        &mut config,
        &explicit_repo_id,
        BindingMode::Explicit,
        Some(&explicit_id),
    )
    .expect("bind");

    let inherit = find_repo(&config, "/repos/inherit").expect("repo");
    let (identity, broken) = effective_identity(&config, inherit);
    assert!(!broken);
    assert_eq!(
        identity.map(|i| i.identity_id.as_str()),
        Some(default_id.as_str())
    );

    let explicit = find_repo(&config, "/repos/explicit").expect("repo");
    let (identity, broken) = effective_identity(&config, explicit);
    assert!(!broken);
    assert_eq!(
        identity.map(|i| i.identity_id.as_str()),
        Some(explicit_id.as_str())
    );

    // 显式绑定的身份被停用：绑定失效，禁止静默回落到默认身份。
    set_identity_status(&mut config, &explicit_id, IdentityStatus::Disabled).expect("disable");
    let explicit = find_repo(&config, "/repos/explicit").expect("repo");
    let (identity, broken) = effective_identity(&config, explicit);
    assert!(broken);
    assert!(identity.is_none());

    // 没有默认身份的继承仓库：未绑定，不算失效。
    set_default_identity(&mut config, None).expect("clear default");
    let inherit = find_repo(&config, "/repos/inherit").expect("repo");
    let (identity, broken) = effective_identity(&config, inherit);
    assert!(!broken);
    assert!(identity.is_none());
}

#[test]
fn check_identity_config_covers_every_derived_state() {
    let mut config = AppConfig::default();
    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "Ada@Example.COM".into(),
        1,
    );
    set_default_identity(&mut config, Some(&identity_id)).expect("set default");
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
    // 继承到默认身份且 Git 实际一致（邮箱大小写不敏感、允许首尾空白）。
    assert_eq!(
        check_identity_config(
            &config,
            find_repo(&config, "/repos/a").expect("repo"),
            Some(("  Ada ", "ada@example.com"))
        ),
        IdentityConfigStatus::Aligned
    );
    // Git 实际不同 → 不一致。
    assert_eq!(
        check_identity_config(
            &config,
            find_repo(&config, "/repos/a").expect("repo"),
            Some(("Bob", "bob@example.com"))
        ),
        IdentityConfigStatus::GitConfigMismatch
    );
    // Git 读取失败 → 无法判断，绝不返回「正常」。
    assert_eq!(
        check_identity_config(&config, find_repo(&config, "/repos/a").expect("repo"), None),
        IdentityConfigStatus::Indeterminate
    );
    // Git 里根本没配齐 → 属于实际与预期不符，要提醒用户去修。
    assert_eq!(
        check_identity_config(
            &config,
            find_repo(&config, "/repos/a").expect("repo"),
            Some(("", ""))
        ),
        IdentityConfigStatus::GitConfigMismatch
    );

    // 没有默认身份也没有显式绑定 → 未绑定（即使 Git 里有配置也不算不一致）。
    set_default_identity(&mut config, None).expect("clear default");
    assert_eq!(
        check_identity_config(
            &config,
            find_repo(&config, "/repos/a").expect("repo"),
            Some(("Ada", "ada@example.com"))
        ),
        IdentityConfigStatus::Unbound
    );
    set_default_identity(&mut config, Some(&identity_id)).expect("restore default");

    // 显式绑定的身份被停用 → 绑定失效，且优先级高于 Git 比较与「读取失败」。
    let disabled_id = new_id();
    add_or_update_identity(
        &mut config,
        disabled_id.clone(),
        String::new(),
        "Cid".into(),
        "cid@example.com".into(),
        2,
    );
    set_repo_binding(
        &mut config,
        &repo_id,
        BindingMode::Explicit,
        Some(&disabled_id),
    )
    .expect("bind");
    set_identity_status(&mut config, &disabled_id, IdentityStatus::Disabled).expect("disable");
    assert_eq!(
        check_identity_config(
            &config,
            find_repo(&config, "/repos/a").expect("repo"),
            Some(("Cid", "cid@example.com"))
        ),
        IdentityConfigStatus::BindingBroken
    );
    // 读取失败也不能掩盖绑定失效。
    assert_eq!(
        check_identity_config(&config, find_repo(&config, "/repos/a").expect("repo"), None),
        IdentityConfigStatus::BindingBroken
    );
}

#[test]
fn a_binding_to_a_missing_identity_is_broken_not_inherited() {
    // 配置被手工编辑后绑定指向不存在的 id：按绑定失效报，绝不静默回落到默认身份。
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180,"default_identity_id":"i-default"},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"binding_mode":"Explicit","bound_identity_id":"i-gone"}],"identities":[{"identity_id":"i-default","label":"","name":"Ada","email":"ada@example.com"}]}"#,
        )
        .expect("write edited config");

    let config = load_config_from(&path).expect("edited config should load");
    let repo = find_repo(&config, "/repos/a").expect("repo");
    assert_eq!(
        check_identity_config(&config, repo, Some(("Ada", "ada@example.com"))),
        IdentityConfigStatus::BindingBroken
    );
}
