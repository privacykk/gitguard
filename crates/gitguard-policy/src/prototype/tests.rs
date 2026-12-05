use super::*;

fn updates() -> Vec<RefUpdate> {
    vec![RefUpdate {
        local_ref: "refs/heads/main".into(),
        local_oid: "a".repeat(40),
        remote_ref: "refs/heads/main".into(),
        remote_oid: "b".repeat(40),
    }]
}

#[test]
fn returns_explicit_decisions_and_reason_codes() {
    let cases = [
        (PrototypePolicy::Allow, Decision::Allow, "explicit_allow"),
        (PrototypePolicy::Deny, Decision::Deny, "explicit_deny"),
        (
            PrototypePolicy::RequireConfirmation,
            Decision::RequireConfirmation,
            "confirmation_required",
        ),
    ];

    for (policy, decision, reason) in cases {
        let result = evaluate(policy, &updates()).expect("policy should evaluate");
        assert_eq!(result.decision, decision);
        assert_eq!(result.reason_code, reason);
    }
}

#[test]
fn unavailable_and_empty_input_fail_closed() {
    assert!(matches!(
        evaluate(PrototypePolicy::Unavailable, &updates()),
        Err(GitGuardError::PolicyUnavailable(_))
    ));
    assert!(matches!(
        evaluate(PrototypePolicy::Allow, &[]),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn rejects_unknown_policy() {
    assert!("implicit-allow".parse::<PrototypePolicy>().is_err());
}
