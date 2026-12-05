use super::*;

use crate::rewrite::RewriteState;

// ---- 正式策略评估（M5）----

fn ref_update(remote_ref: &str) -> RefUpdate {
    RefUpdate {
        local_ref: "refs/heads/topic".into(),
        local_oid: "a".repeat(40),
        remote_ref: remote_ref.into(),
        remote_oid: "b".repeat(40),
    }
}

fn input<'a>(updates: &'a [RefUpdate]) -> PolicyInput<'a> {
    PolicyInput {
        emergency_disabled: false,
        updates,
        rewrites: &[RewriteState::FastForward],
        repository_record: Some("repo-1"),
        repository_protection: Some(true),
        unregistered_default: Decision::RequireConfirmation,
        remote: RemoteState::Valid,
        identity: IdentityState::Known("id-1".into()),
        denied_identity_ids: &[],
        branch_rules: &[],
    }
}

fn decision(input: &PolicyInput<'_>) -> (Decision, String) {
    let result = evaluate_push(input).expect("policy should evaluate");
    (result.decision, result.reason_code)
}

#[test]
fn emergency_disable_denies_everything() {
    let updates = [ref_update("refs/heads/main")];
    let rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Allow,
    }];
    let mut policy_input = input(&updates);
    policy_input.emergency_disabled = true;
    // 即使仓库关闭保护、规则显式允许，紧急禁用仍是最高优先级。
    policy_input.repository_protection = Some(false);
    policy_input.branch_rules = &rules;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::Deny,
            policy_reason::EMERGENCY_DISABLED.to_string()
        )
    );
}

#[test]
fn missing_repository_record_requires_confirmation() {
    let updates = [ref_update("refs/heads/main")];
    let rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Allow,
    }];
    let mut policy_input = input(&updates);
    policy_input.repository_record = None;
    policy_input.repository_protection = Some(false);
    policy_input.branch_rules = &rules;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_RECORD_MISSING.to_string()
        )
    );
}

#[test]
fn invalid_or_unknown_remote_cannot_be_allowed_by_rules() {
    let updates = [ref_update("refs/heads/main")];
    let rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Allow,
    }];
    for remote in [
        RemoteState::UrlChanged,
        RemoteState::NameMissing,
        RemoteState::Unknown,
    ] {
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.remote = remote;
        policy_input.branch_rules = &rules;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::REMOTE_INVALID.to_string()
            ),
            "remote {remote:?} 失效时不得静默沿用旧记录放行"
        );
    }
}

#[test]
fn unresolved_identity_blocks_allow_paths() {
    let updates = [ref_update("refs/heads/main")];
    let allow_rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Allow,
    }];
    let deny_rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Deny,
    }];
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(false);
    policy_input.identity = IdentityState::Unresolved;
    policy_input.branch_rules = &allow_rules;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::IDENTITY_UNRESOLVED.to_string()
        )
    );

    // 显式禁止规则在身份不明时仍然生效（拒绝优先于确认）。
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(false);
    policy_input.identity = IdentityState::Unresolved;
    policy_input.branch_rules = &deny_rules;
    assert_eq!(
        decision(&policy_input),
        (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
    );

    // 未绑定到任何登记身份（Unbound）不阻断：沿用仓库开关的结论。
    let mut policy_input = input(&updates);
    policy_input.identity = IdentityState::Unbound;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_PROTECTED.to_string()
        )
    );
}

#[test]
fn denied_identity_beats_disabled_protection() {
    let updates = [ref_update("refs/heads/main")];
    let denied = ["id-1".to_string()];
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(false);
    policy_input.denied_identity_ids = &denied;
    assert_eq!(
        decision(&policy_input),
        (Decision::Deny, policy_reason::IDENTITY_DENIED.to_string())
    );
}

#[test]
fn rewrite_risk_forces_confirmation_over_rules_and_switches() {
    let updates = [ref_update("refs/heads/main")];
    let rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Allow,
    }];
    for rewrite in [RewriteState::Rewrites, RewriteState::Unknown] {
        let rewrites = &[rewrite];
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.rewrites = rewrites;
        policy_input.branch_rules = &rules;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::HIGH_RISK_REWRITE.to_string()
            ),
            "改写风险 {rewrite:?} 必须强制确认"
        );
    }

    // 删除远端 ref 不丢弃已有提交：不进第 5 层，按其它层结论走。
    let mut deletion = ref_update("refs/heads/main");
    deletion.local_ref = "(delete)".into();
    deletion.local_oid = "0".repeat(40);
    let updates = [deletion];
    let mut policy_input = input(&updates);
    policy_input.rewrites = &[RewriteState::Deletion];
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_PROTECTED.to_string()
        )
    );
}

#[test]
fn deletion_still_follows_deny_rules_and_disabled_protection() {
    let mut deletion = ref_update("refs/heads/main");
    deletion.local_ref = "(delete)".into();
    deletion.local_oid = "0".repeat(40);
    let updates = [deletion];

    // 保护显式关闭时，删除与其它更新一样回落到开关结论；
    // 但命中禁止规则或身份禁令时仍然被挡。
    let mut policy_input = input(&updates);
    policy_input.rewrites = &[RewriteState::Deletion];
    policy_input.repository_protection = Some(false);
    assert_eq!(
        decision(&policy_input),
        (
            Decision::Allow,
            policy_reason::REPOSITORY_DISABLED.to_string()
        )
    );

    let deny_rules = [BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Deny,
    }];
    let mut policy_input = input(&updates);
    policy_input.rewrites = &[RewriteState::Deletion];
    policy_input.branch_rules = &deny_rules;
    assert_eq!(
        decision(&policy_input),
        (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
    );

    // 未知状态（包括未来新增的档位）绝不会被当成放行理由。
    let mut policy_input = input(&updates);
    policy_input.rewrites = &[RewriteState::Unknown];
    policy_input.repository_protection = Some(false);
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::HIGH_RISK_REWRITE.to_string()
        )
    );
}

#[test]
fn branch_rules_follow_deny_confirm_allow_order() {
    let updates = [ref_update("refs/heads/main")];
    let allow_rule = BranchRule {
        pattern: "refs/heads/*".into(),
        decision: Decision::Allow,
    };
    let confirm_rule = BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::RequireConfirmation,
    };
    let deny_rule = BranchRule {
        pattern: "refs/heads/main".into(),
        decision: Decision::Deny,
    };

    // Deny 压过一切规则；其次 RequireConfirmation 压过 Allow；最后才是显式允许。
    let confirm_then_allow = [confirm_rule.clone(), allow_rule.clone()];
    let deny_then_others = [deny_rule.clone(), confirm_rule, allow_rule.clone()];
    let only_allow = [allow_rule];
    let unrelated_deny = [BranchRule {
        pattern: "refs/heads/release-*".into(),
        decision: Decision::Deny,
    }];

    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(false);
    policy_input.branch_rules = &deny_then_others;
    assert_eq!(
        decision(&policy_input),
        (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
    );

    // 没有更高的命中时，显式允许生效。
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(true);
    policy_input.branch_rules = &confirm_then_allow;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::BRANCH_CONFIRMATION.to_string()
        )
    );

    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(true);
    policy_input.branch_rules = &only_allow;
    assert_eq!(
        decision(&policy_input),
        (Decision::Allow, policy_reason::BRANCH_ALLOWED.to_string())
    );

    // 规则按 remote_ref 匹配，无关分支不受影响。
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(true);
    policy_input.branch_rules = &unrelated_deny;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_PROTECTED.to_string()
        )
    );
}

#[test]
fn repository_switch_and_global_default_follow_existing_contract() {
    let updates = [ref_update("refs/heads/main")];
    // 保护开启：需要确认（策略命名空间的 `repository_protected`）。
    assert_eq!(
        decision(&input(&updates)),
        (
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_PROTECTED.to_string()
        )
    );
    // 保护关闭：显式允许。
    let mut policy_input = input(&updates);
    policy_input.repository_protection = Some(false);
    assert_eq!(
        decision(&policy_input),
        (
            Decision::Allow,
            policy_reason::REPOSITORY_DISABLED.to_string()
        )
    );
    // 未登记仓库：回落全局默认。默认要求确认时确认，显式关闭保护时直接放行
    // （docs/SECURITY.md 记录的已知削弱点；高风险改写仍会在更高层被拦下）。
    let mut policy_input = input(&updates);
    policy_input.repository_record = None;
    policy_input.repository_protection = None;
    policy_input.unregistered_default = Decision::RequireConfirmation;
    assert_eq!(
        decision(&policy_input),
        (
            Decision::RequireConfirmation,
            policy_reason::GLOBAL_DEFAULT.to_string()
        )
    );
    let mut policy_input = policy_input.clone();
    policy_input.unregistered_default = Decision::Allow;
    assert_eq!(
        decision(&policy_input),
        (Decision::Allow, policy_reason::GLOBAL_DEFAULT.to_string()),
        "全局默认关闭保护时未登记仓库应直接放行"
    );
}

#[test]
fn evaluate_push_rejects_broken_inputs() {
    let updates = [ref_update("refs/heads/main")];
    let policy_input = input(&[]);
    assert!(matches!(
        evaluate_push(&policy_input),
        Err(GitGuardError::InvalidInput(_))
    ));

    // 改写结论数量对不上：调用方接线错误，按策略不可用处理（fail-closed）。
    let mut policy_input = input(&updates);
    policy_input.rewrites = &[];
    assert!(matches!(
        evaluate_push(&policy_input),
        Err(GitGuardError::PolicyUnavailable(_))
    ));
}
