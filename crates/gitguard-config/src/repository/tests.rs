use std::fs;

use super::*;
use crate::identity::{add_or_update_identity, set_default_identity, set_repo_binding};
use crate::model::{BindingMode, HookStatus};
use crate::store::{load_config_from, save_config_to};
use crate::test_support::{new_id, temp_config_path, tempdir};
use crate::validation::MAX_BRANCH_PATTERN_WILDCARDS;
use gitguard_core::Decision;

#[test]
fn find_repo_locates_by_canonical_path() {
    let mut config = AppConfig::default();
    add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);
    add_or_update_repo(&mut config, "/repos/b".into(), new_id(), false);

    assert!(find_repo(&config, "/repos/a").is_some());
    assert_eq!(
        find_repo(&config, "/repos/b").map(|repo| repo.push_confirmation_enabled),
        Some(false)
    );
    assert!(find_repo(&config, "/repos/missing").is_none());
}

#[test]
fn find_repo_mut_updates_in_place() {
    let mut config = AppConfig::default();
    add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);

    let repo = find_repo_mut(&mut config, "/repos/a").expect("repo should exist");
    repo.hook_status = HookStatus::Healthy;
    repo.push_confirmation_enabled = false;

    let stored = find_repo(&config, "/repos/a").expect("repo should still exist");
    assert_eq!(stored.hook_status, HookStatus::Healthy);
    assert!(!stored.push_confirmation_enabled);
    assert!(find_repo_mut(&mut config, "/repos/missing").is_none());
}

#[test]
fn add_or_update_repo_creates_then_updates() {
    let mut config = AppConfig::default();
    let created_id = new_id();

    let created = add_or_update_repo(&mut config, "/repos/a".into(), created_id.clone(), true);
    assert_eq!(created.repository_id, created_id, "新记录应使用传入的 id");
    assert_eq!(config.repositories.len(), 1);
    assert_eq!(config.repositories[0].hook_status, HookStatus::Unknown);

    // 更新时即使传了另一个 id，也必须沿用已登记的那一个，否则 Hook 里的标记会失配。
    let updated = add_or_update_repo(&mut config, "/repos/a".into(), new_id(), false);
    assert_eq!(updated.repository_id, created_id, "更新时 ID 必须保持不变");
    assert!(!updated.push_confirmation_enabled);
    assert_eq!(config.repositories.len(), 1, "同一路径不能重复登记");
}

#[test]
fn registered_repo_follows_its_own_switch_only() {
    let mut config = AppConfig::default(); // 未登记仓库默认不拦截
    let off_id = new_id();
    add_or_update_repo(&mut config, "/repos/off".into(), off_id.clone(), false);

    // 带 id 命中登记记录：只看该记录自己的开关。
    let matched = resolve_repository(&config, "/repos/off", Some(&off_id));
    assert!(matches!(matched, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));
    // 旧版脚本不带 id，仍按规范路径查记录。
    let by_path = resolve_repository(&config, "/repos/off", None);
    assert!(matches!(by_path, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));
    assert_eq!(
        resolve_repository(&config, "/repos/unregistered", None),
        RepositoryMatch::Unregistered,
        "未登记的仓库应回落到全局默认（默认 false）"
    );

    config
        .global
        .require_confirmation_for_unregistered_repositories = true;
    assert_eq!(
        resolve_repository(&config, "/repos/unregistered", None),
        RepositoryMatch::Unregistered
    );
    // 全局开关不得改写已登记仓库的开关。
    let by_path = resolve_repository(&config, "/repos/off", None);
    assert!(matches!(by_path, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));

    let on_id = new_id();
    add_or_update_repo(&mut config, "/repos/on".into(), on_id.clone(), true);
    let matched = resolve_repository(&config, "/repos/on", Some(&on_id));
    assert!(matches!(matched, RepositoryMatch::Found(repo) if repo.push_confirmation_enabled));
}

#[test]
fn repository_id_lookup_survives_a_moved_repository() {
    let mut config = AppConfig::default();
    let id = new_id();
    add_or_update_repo(&mut config, "/repos/old-path".into(), id.clone(), true);

    // 目录改名或移动后路径不再匹配，但 Hook 里的 id 仍能找到原记录。
    let matched = resolve_repository(&config, "/repos/new-path", Some(&id));
    assert!(matches!(matched, RepositoryMatch::Found(repo) if repo.push_confirmation_enabled));
}

#[test]
fn a_repository_id_without_a_record_must_not_fall_back_to_allow() {
    // 回归：配置文件被删除或回滚后 Hook 仍在。带 id 的脚本必须按「记录丢失」
    // 处理（调用方要求确认），不能因为「查不到记录」就静默放行。
    let config = AppConfig::default();
    let id = new_id();

    assert_eq!(
        resolve_repository(&config, "/repos/a", Some(&id)),
        RepositoryMatch::RecordMissing
    );
    // 对照：旧版脚本没有 id 时只能回落到全局开关（默认关闭）。
    assert_eq!(
        resolve_repository(&config, "/repos/a", None),
        RepositoryMatch::Unregistered
    );
}

#[test]
fn remove_repo_deletes_only_the_matching_record() {
    let mut config = AppConfig::default();
    let first = new_id();
    let second = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), first.clone(), true);
    add_or_update_repo(&mut config, "/repos/b".into(), second.clone(), false);

    assert!(remove_repo(&mut config, &first), "已登记的 id 应移除成功");
    assert_eq!(config.repositories.len(), 1, "只移除命中的那一条");
    assert!(
        find_repo(&config, "/repos/a").is_none(),
        "被移除的路径不应还能查到"
    );
    // 其余记录连同自己的开关一起保留。
    let remaining = find_repo(&config, "/repos/b").expect("another record should stay");
    assert_eq!(remaining.repository_id, second);
    assert!(!remaining.push_confirmation_enabled);

    // 未知 id 返回 false，且不改动任何记录（重复调用同样是 false）。
    assert!(!remove_repo(&mut config, &new_id()));
    assert!(!remove_repo(&mut config, &first));
    assert_eq!(config.repositories.len(), 1);
}

#[test]
fn remove_repo_drops_the_binding_and_snapshot_with_the_record() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());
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
    set_default_identity(&mut config, Some(identity_id.as_str())).expect("set default identity");
    set_repo_binding(
        &mut config,
        &repo_id,
        BindingMode::Explicit,
        Some(&identity_id),
    )
    .expect("bind");
    set_remote_snapshot(
        &mut config,
        &repo_id,
        vec![RemoteRecord {
            name: "origin".into(),
            url: "https://example.com/a.git".into(),
            fetch_url: None,
        }],
    )
    .expect("snapshot");

    assert!(remove_repo(&mut config, &repo_id));

    // 仓库自己的绑定、规则与快照随记录消失；全局默认身份与身份登记表不受影响。
    save_config_to(&config, &path).expect("save config");
    let reloaded = load_config_from(&path).expect("reload config");
    assert!(reloaded.repositories.is_empty());
    assert_eq!(
        reloaded.global.default_identity_id.as_deref(),
        Some(identity_id.as_str())
    );
    assert_eq!(reloaded.identities.len(), 1);
}

#[test]
fn remote_snapshot_validates_and_replaces() {
    let mut config = AppConfig::default();
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

    let remotes = vec![RemoteRecord {
        name: "origin".into(),
        url: "https://example.com/a.git".into(),
        fetch_url: Some("https://example.com/a.git".into()),
    }];
    set_remote_snapshot(&mut config, &repo_id, remotes).expect("合法快照应写入成功");
    assert_eq!(config.repositories[0].remotes.len(), 1);

    // 空名称 / 带空白拒绝。
    let bad = vec![RemoteRecord {
        name: "bad name".into(),
        url: "https://example.com/a.git".into(),
        fetch_url: None,
    }];
    assert!(matches!(
        set_remote_snapshot(&mut config, &repo_id, bad),
        Err(GitGuardError::InvalidInput(_))
    ));
    // fetch URL 带控制字符同样拒绝。
    let bad_fetch = vec![RemoteRecord {
        name: "origin".into(),
        url: "https://example.com/a.git".into(),
        fetch_url: Some("https://example.com/a\u{7}.git".into()),
    }];
    assert!(matches!(
        set_remote_snapshot(&mut config, &repo_id, bad_fetch),
        Err(GitGuardError::InvalidInput(_))
    ));
    // 未知仓库 id 拒绝。
    assert!(matches!(
        set_remote_snapshot(&mut config, &new_id(), Vec::new()),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn remote_snapshot_tolerates_records_without_a_fetch_url() {
    // 旧快照没有 fetch_url 字段，读取时为 None（表示「未知」，不是「与 push 相同」）。
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"remotes":[{"name":"origin","url":"https://example.com/a.git"}]}],"identities":[]}"#,
        )
        .expect("write legacy config");

    let config = load_config_from(&path).expect("legacy remote snapshot should load");
    let remote = &config.repositories[0].remotes[0];
    assert_eq!(remote.url, "https://example.com/a.git");
    assert_eq!(remote.fetch_url, None);
}

#[test]
fn set_repo_rules_are_unaffected_by_binding() {
    // 回归：绑定模式不影响分支规则等其它字段。
    let mut config = AppConfig::default();
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
    let rules = vec![BranchRuleConfig {
        pattern: "refs/heads/main".into(),
        decision: Decision::Deny,
    }];
    set_branch_rules(&mut config, &repo_id, rules).expect("rules");

    let identity_id = new_id();
    add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        "Ada".into(),
        "ada@example.com".into(),
        1,
    );
    set_repo_binding(
        &mut config,
        &repo_id,
        BindingMode::Explicit,
        Some(&identity_id),
    )
    .expect("bind");
    assert_eq!(config.repositories[0].branch_rules.len(), 1);

    set_repo_binding(&mut config, &repo_id, BindingMode::Inherit, None).expect("unbind");
    assert_eq!(config.repositories[0].branch_rules.len(), 1);
}

#[test]
fn set_branch_rules_validates_patterns() {
    let mut config = AppConfig::default();
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

    let rules = vec![BranchRuleConfig {
        pattern: "refs/heads/main".into(),
        decision: Decision::Deny,
    }];
    set_branch_rules(&mut config, &repo_id, rules).expect("合法规则应写入");
    assert_eq!(config.repositories[0].branch_rules.len(), 1);

    // 带空白的模式拒绝，且不会部分写入。
    let bad = vec![BranchRuleConfig {
        pattern: "refs/heads/has space".into(),
        decision: Decision::Allow,
    }];
    assert!(matches!(
        set_branch_rules(&mut config, &repo_id, bad),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert_eq!(
        config.repositories[0].branch_rules.len(),
        1,
        "校验失败应保留旧规则"
    );
}

#[test]
fn set_branch_rules_limits_wildcard_count() {
    // BUG-10 防护：与 gitguard_policy 使用同名常量与同样的错误文案。
    let mut config = AppConfig::default();
    let repo_id = new_id();
    add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

    for pattern in [
        "*".repeat(MAX_BRANCH_PATTERN_WILDCARDS),
        "?".repeat(MAX_BRANCH_PATTERN_WILDCARDS),
    ] {
        let rules = vec![BranchRuleConfig {
            pattern,
            decision: Decision::Deny,
        }];
        set_branch_rules(&mut config, &repo_id, rules).expect("上限之内的模式应接受");
    }

    for pattern in [
        "*".repeat(MAX_BRANCH_PATTERN_WILDCARDS + 1),
        format!(
            "refs/heads/{}",
            "?".repeat(MAX_BRANCH_PATTERN_WILDCARDS + 1)
        ),
    ] {
        assert!(
            matches!(
                set_branch_rules(
                    &mut config,
                    &repo_id,
                    vec![BranchRuleConfig {
                        pattern: pattern.clone(),
                        decision: Decision::Allow,
                    }]
                ),
                Err(GitGuardError::InvalidInput(_))
            ),
            "通配符超过上限的模式 {pattern:?} 应被拒绝"
        );
    }
}
