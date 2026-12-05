//! 分支规则与 remote 快照。

use super::*;

#[test]
fn sync_remotes_records_a_distinct_fetch_url() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(
        &repo.root,
        &["remote", "add", "origin", "https://example.com/a.git"],
    );
    git(
        &repo.root,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://push.example.com/a.git",
        ],
    );
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    state.sync_remotes(&view.repository_id).expect("sync");

    let settings = state.settings();
    let remote = &settings.repositories[0].remotes[0];
    assert_eq!(remote.url, "https://push.example.com/a.git");
    assert_eq!(
        remote.fetch_url.as_deref(),
        Some("https://example.com/a.git")
    );
}

#[test]
fn branch_rules_persist_with_stable_decision_codes() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    state
        .save_branch_rules(
            &view.repository_id,
            vec![BranchRuleConfig {
                pattern: "release/**".into(),
                decision: Decision::Deny,
            }],
        )
        .expect("save branch rules");

    let settings = state.settings();
    assert_eq!(settings.repositories[0].branch_rules.len(), 1);
    assert_eq!(settings.repositories[0].branch_rules[0].decision, "deny");

    // 空模式不落盘：写入边界校验；未知决策取值 fail-closed。
    assert!(matches!(
        state.save_branch_rules(
            &view.repository_id,
            vec![BranchRuleConfig {
                pattern: String::new(),
                decision: Decision::Allow,
            }],
        ),
        Err(error) if error.code == ERROR_BRANCH_RULE_INVALID
    ));
    assert_eq!(
        parse_decision("allow").expect("allow parses"),
        Decision::Allow
    );
    assert_eq!(
        parse_decision("maybe")
            .expect_err("unknown decision must be rejected")
            .code,
        ERROR_BRANCH_RULE_INVALID
    );
}

#[test]
fn sync_remotes_snapshots_and_redacts_urls() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    let cli = temp.path().join("gitguard");
    fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
    let view = state
        .add_repository(&repo.root, &cli, true)
        .expect("repository should be added");

    git(
        &repo.root,
        &[
            "remote",
            "add",
            "origin",
            "https://user:secret@example.com/team/repo.git",
        ],
    );
    state
        .sync_remotes(&view.repository_id)
        .expect("sync remotes");

    let settings = state.settings();
    assert_eq!(settings.repositories[0].remotes.len(), 1);
    let remote = &settings.repositories[0].remotes[0];
    assert_eq!(remote.name, "origin");
    assert!(
        !remote.url.contains("secret"),
        "snapshot display must be redacted"
    );
}
