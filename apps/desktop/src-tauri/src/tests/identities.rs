//! 身份登记、默认身份、禁止清单、绑定与配置生效检测。

use super::*;

#[test]
fn identity_lifecycle_persists_and_requires_a_replacement_when_in_use() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    let identity = state
        .save_identity(
            None,
            "work".into(),
            "Alice Li".into(),
            "alice@example.com".into(),
        )
        .expect("save identity");
    state
        .set_identity_denied(&identity.identity_id, true)
        .expect("deny identity");
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(identity.identity_id.clone()),
        )
        .expect("bind identity");

    let settings = state.settings();
    assert_eq!(settings.identities.len(), 1);
    assert!(settings.identities[0].denied);
    assert_eq!(settings.identities[0].status, "active");
    assert_eq!(settings.identities[0].referenced_repo_count, 1);
    assert_eq!(settings.repositories[0].binding_mode, "explicit");
    assert_eq!(settings.repositories[0].identity_status, "explicit");
    assert_eq!(
        settings.repositories[0].bound_identity_id.as_deref(),
        Some(identity.identity_id.as_str())
    );

    // 被显式绑定且没给接替者：拒绝删除，绑定与禁止项不变。
    assert!(matches!(
        state.remove_identity(&identity.identity_id, None),
        Err(error) if error.code == ERROR_IDENTITY_IN_USE
    ));
    let settings = state.settings();
    assert_eq!(settings.identities.len(), 1);

    // 给出接替者：换绑与禁止项一起迁移，不留悬空引用。
    let replacement = state
        .save_identity(
            None,
            "personal".into(),
            "Ada".into(),
            "ada@example.com".into(),
        )
        .expect("save replacement");
    state
        .remove_identity(&identity.identity_id, Some(&replacement.identity_id))
        .expect("remove with replacement");
    let settings = state.settings();
    assert_eq!(settings.identities.len(), 1);
    assert_eq!(
        settings.global.denied_identity_ids,
        vec![replacement.identity_id.clone()]
    );
    assert_eq!(
        settings.repositories[0].bound_identity_id.as_deref(),
        Some(replacement.identity_id.as_str())
    );

    // 未知 id 拒绝。
    assert!(matches!(
        state.remove_identity("ghost", None),
        Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
    ));
    // 接替者不存在也拒绝，且不留下半个换绑。
    assert!(matches!(
        state.remove_identity(&replacement.identity_id, Some("ghost")),
        Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
    ));
    assert!(state.settings().identities.len() == 1);
}

#[test]
fn identities_are_keyed_by_id_and_allow_the_same_email() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);

    let first = state
        .save_identity(
            None,
            String::new(),
            "Alice".into(),
            "Alice@Example.com".into(),
        )
        .expect("save first");
    let second = state
        .save_identity(
            None,
            "renamed".into(),
            "Alice Li".into(),
            "  alice@example.com ".into(),
        )
        .expect("save second");

    assert_ne!(
        first.identity_id, second.identity_id,
        "同一邮箱可以登记多个身份（设计 2.1）"
    );
    assert_eq!(state.settings().identities.len(), 2);

    // 按 id 更新的是原记录，不新增也不换 id。
    let updated = state
        .save_identity(
            Some(second.identity_id.clone()),
            "renamed".into(),
            "Alice Li".into(),
            "alice@example.com".into(),
        )
        .expect("update by id");
    assert_eq!(updated.identity_id, second.identity_id);
    assert_eq!(state.settings().identities.len(), 2);

    // 形状非法（邮箱、展示名含控制字符）一律拒绝。
    assert!(matches!(
        state.save_identity(None, String::new(), "Alice".into(), "not-an-email".into()),
        Err(error) if error.code == ERROR_IDENTITY_INVALID
    ));
    assert!(matches!(
        state.save_identity(
            None,
            "bad\u{1}label".into(),
            "Alice".into(),
            "alice@example.com".into()
        ),
        Err(error) if error.code == ERROR_IDENTITY_INVALID
    ));
}

#[test]
fn default_identity_and_status_are_persisted_with_audit_events() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let first = state
        .save_identity(None, String::new(), "Ada".into(), "ada@example.com".into())
        .expect("save first");
    let second = state
        .save_identity(None, "备用".into(), "Bob".into(), "bob@example.com".into())
        .expect("save second");

    state
        .set_default_identity(Some(first.identity_id.clone()))
        .expect("set default");
    let settings = state.settings();
    assert_eq!(
        settings.global.default_identity_id.as_deref(),
        Some(first.identity_id.as_str())
    );
    assert!(settings
        .identities
        .iter()
        .any(|identity| identity.identity_id == first.identity_id && identity.is_default));

    // 默认身份不能直接停用；交接默认位后可以。
    assert!(matches!(
        state.set_identity_status(&first.identity_id, IdentityStatus::Disabled),
        Err(error) if error.code == ERROR_IDENTITY_INVALID
    ));
    state
        .set_default_identity(Some(second.identity_id.clone()))
        .expect("handover");
    state
        .set_identity_status(&first.identity_id, IdentityStatus::Disabled)
        .expect("disable the former default");
    assert_eq!(
        state
            .settings()
            .identities
            .iter()
            .find(|identity| identity.identity_id == first.identity_id)
            .expect("first identity")
            .status,
        "disabled"
    );

    // 禁止清单直接改变放行判定，变更必须留下审计行（禁止与解禁各一条）。
    state
        .set_identity_denied(&first.identity_id, true)
        .expect("deny the disabled identity");
    state
        .set_identity_denied(&first.identity_id, false)
        .expect("lift the denial");

    // 停用的身份不能成为默认。
    assert!(matches!(
        state.set_default_identity(Some(first.identity_id.clone())),
        Err(error) if error.code == ERROR_IDENTITY_INVALID
    ));
    assert!(matches!(
        state.set_default_identity(Some("ghost".into())),
        Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
    ));

    // 身份事件与推送事件共用一个文件，按行形状分派；这里只应有身份行。
    let tail = gitguard_audit::read_events_from(&gitguard_audit::audit_file_path(temp.path()), 50)
        .expect("read audit log");
    assert!(tail.events.is_empty(), "身份变更不应产生推送事件");
    let actions: Vec<&str> = tail
        .identity_events
        .iter()
        .map(|event| event.action.as_str())
        .collect();
    assert!(actions.contains(&"identity_created"));
    assert!(actions.contains(&"identity_default_changed"));
    assert!(actions.contains(&"identity_disabled"));
    assert!(actions.contains(&"identity_denied"));
    assert!(actions.contains(&"identity_undenied"));
    assert_eq!(tail.skipped_lines, 0, "写入的行都应可解析");
}

#[test]
fn binding_mode_inherit_falls_back_to_the_default_identity_only() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    let identity = state
        .save_identity(None, String::new(), "Ada".into(), "ada@example.com".into())
        .expect("save identity");

    // 继承模式 + 有默认身份 → inherited；改默认身份不会回写仓库绑定。
    state
        .set_default_identity(Some(identity.identity_id.clone()))
        .expect("set default");
    assert_eq!(
        state.settings().repositories[0].identity_status,
        "inherited"
    );
    assert_eq!(state.settings().repositories[0].bound_identity_id, None);

    // 切回继承模式会清掉显式绑定；没有默认身份时就是未绑定。
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(identity.identity_id.clone()),
        )
        .expect("explicit bind");
    state
        .set_repo_binding(&view.repository_id, BindingMode::Inherit, None)
        .expect("back to inherit");
    state.set_default_identity(None).expect("clear default");
    let settings = state.settings();
    assert_eq!(settings.repositories[0].binding_mode, "inherit");
    assert_eq!(settings.repositories[0].identity_status, "unbound");

    // 未知取值 fail-closed：既不猜模式也不猜仓库。
    assert!(matches!(
        parse_binding_mode("whatever"),
        Err(error) if error.code == ERROR_IDENTITY_INVALID
    ));
    assert!(matches!(
        state.set_repo_binding("ghost", BindingMode::Inherit, None),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
}

#[test]
fn inspect_identity_config_is_read_only_and_reports_the_effective_layer() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "Ada Lovelace"]);
    git(&repo.root, &["config", "user.email", "ada@example.com"]);
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    let bound = state
        .save_identity(
            None,
            String::new(),
            "Ada Lovelace".into(),
            "ADA@example.com".into(),
        )
        .expect("save identity");
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(bound.identity_id.clone()),
        )
        .expect("bind");

    let aligned = state
        .inspect_identity_config(&view.repository_id)
        .expect("inspect");
    assert_eq!(aligned.status, "aligned");
    assert!(!aligned.mismatch);
    assert!(aligned
        .layers
        .iter()
        .any(|layer| layer.scope == "local" && layer.key == "user.email"));

    // 改绑另一个身份：Git 实际不会跟着变 → 不一致（只展示，绝不代用户写 Git）。
    let other = state
        .save_identity(None, String::new(), "Bob".into(), "bob@example.com".into())
        .expect("save other");
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(other.identity_id.clone()),
        )
        .expect("rebind");
    let mismatch = state
        .inspect_identity_config(&view.repository_id)
        .expect("inspect again");
    assert_eq!(mismatch.status, "git_config_mismatch");
    assert!(mismatch.mismatch);
    assert_eq!(
        mismatch.expected.expect("expected").name.as_deref(),
        Some("Bob")
    );
    assert_eq!(
        mismatch.actual.expect("actual").email.as_deref(),
        Some("ada@example.com")
    );
    // 诊断是只读的：仓库本地配置没被动过。
    assert_eq!(
        git_stdout(&repo.root, &["config", "--local", "user.email"]).trim(),
        "ada@example.com"
    );

    assert!(matches!(
        state.inspect_identity_config("ghost"),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
}

#[test]
fn applying_an_identity_writes_only_the_repository_local_config() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    let identity = state
        .save_identity(
            None,
            "work".into(),
            "Ada Lovelace".into(),
            "ada@example.com".into(),
        )
        .expect("save identity");
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(identity.identity_id.clone()),
        )
        .expect("bind identity");

    // 预览只读：给出目标层与改前 / 改后值，此刻还没有写任何 Git 配置。
    let preview = state
        .preview_identity_apply(&view.repository_id)
        .expect("preview the apply");
    assert_eq!(preview.expected_name, "Ada Lovelace");
    assert_eq!(preview.expected_email, "ada@example.com");
    assert_eq!(
        preview.repository_path,
        repo.root
            .canonicalize()
            .expect("canonicalize the test repository")
            .to_string_lossy()
    );
    assert_eq!(preview.status, "git_config_mismatch");
    assert_eq!(
        String::from_utf8(try_git(&repo.root, &["config", "--local", "--get", "user.name"]).stdout)
            .expect("UTF-8 stdout")
            .trim(),
        "",
        "预览不得写入 Git 配置"
    );

    let applied = state
        .apply_identity_config(&view.repository_id)
        .expect("apply the identity");
    assert_eq!(applied.local_name.as_deref(), Some("Ada Lovelace"));
    assert_eq!(applied.local_email.as_deref(), Some("ada@example.com"));
    assert_eq!(applied.current_name.as_deref(), Some("Ada Lovelace"));
    assert_eq!(applied.status, "aligned");

    // 只写仓库本地配置，且是 `user.name` / `user.email` 这两个键。
    assert_eq!(
        git_stdout(&repo.root, &["config", "--local", "--get", "user.name"]).trim(),
        "Ada Lovelace"
    );
    assert_eq!(
        git_stdout(&repo.root, &["config", "--local", "--get", "user.email"]).trim(),
        "ada@example.com"
    );

    // 应用配置在身份审计里留一条稳定事件。
    let tail = gitguard_audit::read_events_from(&state.audit_path, 50).expect("read audit");
    assert!(
        tail.identity_events
            .iter()
            .any(|event| event.action.as_str() == "identity_config_applied"),
        "应用配置应写入身份审计事件"
    );
    assert_eq!(
        tail.config_events.len(),
        1,
        "只有 hook_installed 一条配置事件"
    );
}

#[test]
fn applying_without_an_expected_identity_is_unavailable() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    // 继承模式 + 没有全局默认身份 = 没有可应用的对象。
    assert!(matches!(
        state.preview_identity_apply(&view.repository_id),
        Err(error) if error.code == ERROR_IDENTITY_APPLY_UNAVAILABLE
    ));
    assert!(matches!(
        state.apply_identity_config(&view.repository_id),
        Err(error) if error.code == ERROR_IDENTITY_APPLY_UNAVAILABLE
    ));
    // 未知仓库优先报 repository_not_found。
    assert!(matches!(
        state.apply_identity_config("ghost"),
        Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
    ));
}

#[test]
fn a_worktree_override_makes_apply_fail_and_rolls_the_local_values_back() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");
    let identity = state
        .save_identity(None, String::new(), "Ada".into(), "ada@example.com".into())
        .expect("save identity");
    state
        .set_repo_binding(
            &view.repository_id,
            BindingMode::Explicit,
            Some(identity.identity_id.clone()),
        )
        .expect("bind identity");

    // worktree 配置的优先级高于 local：写 local 之后回读仍不一致。
    git(
        &repo.root,
        &["config", "--local", "extensions.worktreeConfig", "true"],
    );
    git(
        &repo.root,
        &["config", "--worktree", "user.name", "Worktree Override"],
    );

    assert!(matches!(
        state.apply_identity_config(&view.repository_id),
        Err(error) if error.code == ERROR_IDENTITY_APPLY_VERIFICATION_FAILED
    ));
    // 失败必须回滚：local 键恢复成写入前的状态（原本没有配置）。
    assert_eq!(
        gitguard_git::local_identity(&repo.root).expect("read local identity"),
        gitguard_git::LocalIdentity {
            name: None,
            email: None,
        }
    );
    // 失败不写审计事件。
    let tail = gitguard_audit::read_events_from(&state.audit_path, 50).expect("read audit");
    assert!(
        !tail
            .identity_events
            .iter()
            .any(|event| event.action.as_str() == "identity_config_applied"),
        "失败的写入不得记录为已应用"
    );
}
