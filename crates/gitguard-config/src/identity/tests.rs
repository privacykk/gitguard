use std::fs;

use super::*;
use crate::repository::add_or_update_repo;
use crate::store::{load_config_from, save_config_to};
use crate::test_support::{new_id, temp_config_path, tempdir};

#[test]
fn add_or_update_identity_keys_by_id_and_allows_shared_emails() {
    let mut config = AppConfig::default();
    let id = new_id();
    add_or_update_identity(
        &mut config,
        id.clone(),
        "个人".into(),
        "Ada".into(),
        "Ada@Example.com".into(),
        100,
    );
    assert_eq!(config.identities.len(), 1);
    assert_eq!(config.identities[0].created_at_epoch_secs, 100);

    // 同 id 再次写入是更新：保留 created_at，刷新 updated_at。
    add_or_update_identity(
        &mut config,
        id.clone(),
        "工作".into(),
        "Ada L".into(),
        "ada@example.com".into(),
        200,
    );
    assert_eq!(config.identities.len(), 1);
    assert_eq!(config.identities[0].label, "工作");
    assert_eq!(config.identities[0].created_at_epoch_secs, 100);
    assert_eq!(config.identities[0].updated_at_epoch_secs, 200);

    // 同一邮箱可以属于另一个身份：不强绑唯一。
    let other = new_id();
    add_or_update_identity(
        &mut config,
        other.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        300,
    );
    assert_eq!(config.identities.len(), 2);

    let found = find_identity_by_email(&config, "  ADA@example.com ");
    assert!(found.is_some(), "归一化邮箱仍可用于策略匹配");
    assert!(find_identity(&config, &id).is_some());
    assert!(find_identity(&config, "ghost").is_none());
    assert!(find_identity_by_email(&config, "nobody@example.com").is_none());
    assert!(find_identity_by_email(&config, "   ").is_none());
}

#[test]
fn default_identity_follows_active_constraints() {
    let mut config = AppConfig::default();
    let id = new_id();
    add_or_update_identity(
        &mut config,
        id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );

    // 未登记的 id 拒绝；None 总可以（取消默认）。
    assert!(matches!(
        set_default_identity(&mut config, Some("ghost")),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(set_default_identity(&mut config, Some(&id)).is_ok());
    assert_eq!(
        config.global.default_identity_id.as_deref(),
        Some(id.as_str())
    );
    assert!(set_default_identity(&mut config, None).is_ok());
    assert_eq!(config.global.default_identity_id, None);

    // 停用的身份不能当默认：先取消默认再停用，重新指定时拒绝。
    assert!(set_default_identity(&mut config, None).is_ok());
    assert!(set_identity_status(&mut config, &id, IdentityStatus::Disabled).is_ok());
    assert!(matches!(
        set_default_identity(&mut config, Some(&id)),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn default_identity_cannot_be_disabled_or_removed_without_replacement() {
    let mut config = AppConfig::default();
    let default_id = new_id();
    let other_id = new_id();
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
        other_id.clone(),
        String::new(),
        "Bob".into(),
        "bob@example.com".into(),
        1,
    );
    set_default_identity(&mut config, Some(&default_id)).expect("set default");

    // 停用与删除默认身份都必须先交接默认权。
    assert!(matches!(
        set_identity_status(&mut config, &default_id, IdentityStatus::Disabled),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        remove_identity(&mut config, &default_id, None),
        Err(GitGuardError::InvalidInput(_))
    ));
    // 带替代身份的删除会交接默认与禁止清单（替代身份此时仍为启用）。
    config.global.denied_identity_ids.push(default_id.clone());
    remove_identity(&mut config, &default_id, Some(&other_id)).expect("remove with replacement");
    assert_eq!(
        config.global.default_identity_id.as_deref(),
        Some(other_id.as_str())
    );
    assert_eq!(config.global.denied_identity_ids, vec![other_id.clone()]);
    assert!(find_identity(&config, &default_id).is_none());
    // 接手默认位的身份同样不能直接停用；取消默认后才能（软删除思路）。
    assert!(matches!(
        set_identity_status(&mut config, &other_id, IdentityStatus::Disabled),
        Err(GitGuardError::InvalidInput(_))
    ));
    set_default_identity(&mut config, None).expect("clear default");
    assert!(set_identity_status(&mut config, &other_id, IdentityStatus::Disabled).is_ok());
}

#[test]
fn remove_identity_checks_explicit_references() {
    let mut config = AppConfig::default();
    let identity_id = new_id();
    let replacement_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    add_or_update_identity(
        &mut config,
        replacement_id.clone(),
        String::new(),
        "Bob".into(),
        "bob@example.com".into(),
        1,
    );
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
    set_repo_binding(
        &mut config,
        &repo_id,
        BindingMode::Explicit,
        Some(&identity_id),
    )
    .expect("explicit bind");

    // 被显式引用且未给替代：拒绝，配置不变。
    assert!(matches!(
        remove_identity(&mut config, &identity_id, None),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(find_identity(&config, &identity_id).is_some());

    // 给出替代：批量换绑后删除。
    remove_identity(&mut config, &identity_id, Some(&replacement_id))
        .expect("remove with replacement");
    assert!(config
        .identities
        .iter()
        .all(|identity| identity.identity_id != identity_id));
    assert_eq!(
        config.repositories[0].bound_identity_id.as_deref(),
        Some(replacement_id.as_str())
    );
    // 保护开关不受影响。
    assert!(config.repositories[0].push_confirmation_enabled);

    // 未知 id / 替代指向自身都拒绝。
    assert!(matches!(
        remove_identity(&mut config, "ghost", None),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        remove_identity(&mut config, &replacement_id, Some(&replacement_id)),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn remove_identity_refuses_a_disabled_replacement() {
    // 换绑目标必须已登记且启用：否则换过去就是绑到一个停用身份，立刻变成绑定失效。
    let mut config = AppConfig::default();
    let identity_id = new_id();
    let disabled_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    add_or_update_identity(
        &mut config,
        disabled_id.clone(),
        String::new(),
        "Bob".into(),
        "bob@example.com".into(),
        1,
    );
    set_identity_status(&mut config, &disabled_id, IdentityStatus::Disabled).expect("disable");

    assert!(matches!(
        remove_identity(&mut config, &identity_id, Some(&disabled_id)),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(find_identity(&config, &identity_id).is_some());
}

#[test]
fn remove_identity_clears_inherit_reference_bindings() {
    // 继承模式下的历史参考绑定（旧数据直写 bound_identity_id）不阻挡删除，
    // 删除时级联清掉，不留悬空引用。
    let mut config = AppConfig::default();
    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id, true);
    config.repositories[0].bound_identity_id = Some(identity_id.clone());

    remove_identity(&mut config, &identity_id, None).expect("inherit binding must not block");
    assert!(config.identities.is_empty());
    assert_eq!(config.repositories[0].bound_identity_id, None);
    // 保护开关不因解绑而改变。
    assert!(config.repositories[0].push_confirmation_enabled);
}

#[test]
fn referencing_repositories_only_counts_explicit_bindings() {
    let mut config = AppConfig::default();
    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    let explicit_id = new_id();
    add_or_update_repo(
        &mut config,
        "/repos/explicit".into(),
        explicit_id.clone(),
        true,
    );
    set_repo_binding(
        &mut config,
        &explicit_id,
        BindingMode::Explicit,
        Some(&identity_id),
    )
    .expect("bind");
    let inherit_id = new_id();
    add_or_update_repo(&mut config, "/repos/inherit".into(), inherit_id, true);
    config.repositories[1].bound_identity_id = Some(identity_id.clone());

    let references = referencing_repositories(&config, &identity_id);
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].canonical_path, "/repos/explicit");
    assert!(referencing_repositories(&config, "ghost").is_empty());
}

#[test]
fn set_repo_binding_validates_targets() {
    let mut config = AppConfig::default();
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );

    // 未知仓库 / 未知身份 / 显式模式缺 id 都拒绝。
    assert!(matches!(
        set_repo_binding(
            &mut config,
            "ghost",
            BindingMode::Explicit,
            Some(&identity_id)
        ),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        set_repo_binding(&mut config, &repo_id, BindingMode::Explicit, Some("ghost")),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        set_repo_binding(&mut config, &repo_id, BindingMode::Explicit, None),
        Err(GitGuardError::InvalidInput(_))
    ));
    // 停用身份不能被显式绑定。
    assert!(set_identity_status(&mut config, &identity_id, IdentityStatus::Disabled).is_ok());
    assert!(matches!(
        set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&identity_id)
        ),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(set_identity_status(&mut config, &identity_id, IdentityStatus::Active).is_ok());

    assert!(set_repo_binding(
        &mut config,
        &repo_id,
        BindingMode::Explicit,
        Some(&identity_id)
    )
    .is_ok());
    assert_eq!(config.repositories[0].binding_mode, BindingMode::Explicit);
    assert_eq!(
        config.repositories[0].bound_identity_id.as_deref(),
        Some(identity_id.as_str())
    );

    // 切回继承模式会清空显式绑定。
    assert!(set_repo_binding(&mut config, &repo_id, BindingMode::Inherit, None).is_ok());
    assert_eq!(config.repositories[0].binding_mode, BindingMode::Inherit);
    assert_eq!(config.repositories[0].bound_identity_id, None);
}

#[test]
fn a_disabled_identity_is_still_matched_by_email_for_policy() {
    // 固化现状（P0 不改策略语义）：停用只约束绑定与展示，邮箱匹配仍命中已登记身份。
    let mut config = AppConfig::default();
    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    set_identity_status(&mut config, &identity_id, IdentityStatus::Disabled).expect("disable");

    assert!(find_identity_by_email(&config, "ADA@example.com").is_some());
    // 但显式绑定会被拒绝。
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
    assert!(matches!(
        set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&identity_id)
        ),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn identity_model_round_trips_with_defaults() {
    // 旧配置文件（没有新字段）读取时全部落到默认值；新字段保存后能往返。
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true}],"identities":[{"identity_id":"i-1","label":"","name":"Ada","email":"ada@example.com"}]}"#,
        )
        .expect("write legacy config");

    let config = load_config_from(&path).expect("legacy identity config should load");
    assert_eq!(config.identities[0].status, IdentityStatus::Active);
    assert_eq!(config.identities[0].created_at_epoch_secs, 0);
    assert_eq!(config.global.default_identity_id, None);
    assert_eq!(config.repositories[0].binding_mode, BindingMode::Inherit);

    save_config_to(&config, &path).expect("save");
    let loaded = load_config_from(&path).expect("reload");
    assert_eq!(loaded, config);
}
