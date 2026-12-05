use crate::test_support::{ref_update, TestRepo, OID_A, ZERO_OID};

use super::*;

#[test]
fn valid_oid_accepts_sha1_and_sha256_lengths() {
    assert!(valid_oid(OID_A));
    assert!(valid_oid(&"0123456789abcdef".repeat(4)));
    assert!(!valid_oid(""));
    assert!(!valid_oid(&"a".repeat(39)));
    assert!(!valid_oid(&"a".repeat(41)));
    assert!(!valid_oid(&"g".repeat(40)));
}

#[test]
fn zero_oid_requires_a_full_object_id() {
    assert!(is_zero_oid(ZERO_OID));
    assert!(is_zero_oid(&"0".repeat(64)));
    assert!(!is_zero_oid(""));
    assert!(!is_zero_oid("0"), "单字符 0 不是全零 OID");
    assert!(!is_zero_oid("00"));
    assert!(!is_zero_oid(&format!("{}1", "0".repeat(39))));
    assert!(!is_zero_oid(OID_A));
}

#[test]
fn invalid_object_ids_are_reported_without_echoing_them() {
    // OID 来自 Hook stdin：错误信息只写形状（字节数），不回显原始内容。
    let hostile_new = format!("{}1\u{1b}[31m", "0".repeat(39));
    let error = log_push_args("origin", ZERO_OID, &hostile_new)
        .expect_err("a malformed new object ID must be rejected");
    let text = error.to_string();
    assert!(matches!(error, GitGuardError::InvalidInput(_)), "{error:?}");
    assert!(text.contains("new object ID is invalid"), "{text}");
    assert!(
        text.contains(&format!("<{} bytes>", hostile_new.len())),
        "{text}"
    );
    assert!(!text.contains('\u{1b}'), "错误信息不得回显控制字符：{text}");
    assert!(!text.contains("[31m"), "错误信息不得回显 ANSI 序列：{text}");

    // 长度正好 40 但含非十六进制字符：同样只写长度，不回显。
    let hostile_old = "\u{1b}".repeat(40);
    let error = log_push_args("origin", &hostile_old, OID_A)
        .expect_err("a malformed old object ID must be rejected");
    let text = error.to_string();
    assert!(text.contains("old object ID is invalid"), "{text}");
    assert!(text.contains("<40 bytes>"), "{text}");
    assert!(!text.contains('\u{1b}'), "错误信息不得回显控制字符：{text}");
}

#[test]
fn verify_preconditions_accepts_unchanged_refs_and_skips_deletions() {
    let repo = TestRepo::new();
    let head = repo.commit("initial commit");
    let updates = [
        ref_update("refs/heads/main", &head),
        ref_update("(delete)", ZERO_OID),
    ];

    verify_push_preconditions(&repo.root, &updates).expect("preconditions should hold");
}

#[test]
fn verify_preconditions_rejects_a_ref_that_moved() {
    let repo = TestRepo::new();
    let stale = repo.commit("initial commit");
    repo.commit("second commit");

    let error = verify_push_preconditions(&repo.root, &[ref_update("refs/heads/main", &stale)])
        .expect_err("stale ref must be rejected");
    assert!(matches!(error, GitGuardError::InvalidInput(_)));
    assert!(error
        .to_string()
        .contains("has changed since confirmation request"));
}

#[test]
fn verify_preconditions_rejects_missing_refs_and_option_like_names() {
    let repo = TestRepo::new();
    repo.commit("initial commit");

    let missing = ref_update("refs/heads/does-not-exist", OID_A);
    assert!(matches!(
        verify_push_preconditions(&repo.root, &[missing]),
        Err(GitGuardError::InvalidInput(_))
    ));

    // 以 `-` 开头的 ref 名可能被 Git 当成选项，必须在执行前拒绝。
    let injected = ref_update("--help", OID_A);
    assert!(matches!(
        verify_push_preconditions(&repo.root, &[injected]),
        Err(GitGuardError::InvalidInput(_))
    ));
}
