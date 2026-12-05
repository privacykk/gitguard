use std::fs;

use crate::test_support::{git, git_stdout, ref_update, TestRepo, OID_A, OID_B, ZERO_OID};

use super::*;

/// 以指定 committer 邮箱产生一次提交。
fn commit_as(repo: &TestRepo, subject: &str, email: &str) {
    fs::write(repo.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
    git(&repo.root, &["add", "file.txt"]);
    git(
        &repo.root,
        &[
            "-c",
            &format!("user.email={email}"),
            "commit",
            "-m",
            subject,
        ],
    );
}

#[test]
fn parses_commit_lines_and_skips_malformed_rows() {
    // 两行合法记录之间混入普通文本、空行和字段数量不对的行，都应被跳过。
    let stdout = format!(
        "{OID_A}\x1faaaaaaa\x1fAlice\x1f2026-10-24T09:30:00+08:00\x1ffeat: first\n\
         not a commit line\n\
         {OID_B}\x1fbbbbbbb\x1fBob\x1f2026-10-24T10:00:00+08:00\x1ffix: second\n\
         extra\x1ffields\x1fare\x1fignored\x1fhere\x1fand-more\n\
         \n"
    );

    let commits = parse_commit_lines(&stdout);
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].sha, OID_A);
    assert_eq!(commits[0].short_sha, "aaaaaaa");
    assert_eq!(commits[0].author, "Alice");
    assert_eq!(commits[0].subject, "feat: first");
    assert_eq!(commits[1].sha, OID_B);
    assert_eq!(commits[1].timestamp, "2026-10-24T10:00:00+08:00");
    assert_eq!(commits[1].subject, "fix: second");
}

#[test]
fn lists_commits_between_two_oids() {
    let repo = TestRepo::new();
    let first = repo.commit("initial commit");
    let second = repo.commit("second commit");

    let commits = list_commits(&repo.root, "origin", &first, &second).expect("list commits");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].sha, second);
    assert_eq!(commits[0].subject, "second commit");
    assert!(!commits[0].short_sha.is_empty());
    assert!(commits[0].timestamp.contains('T'));
}

#[test]
fn lists_all_commits_for_a_new_branch() {
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let head = repo.commit("second commit");
    repo.add_bare_origin();

    let commits = list_commits(&repo.root, "origin", ZERO_OID, &head).expect("list commits");
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].subject, "second commit");
    assert_eq!(commits[1].subject, "initial commit");
}

#[test]
fn new_branch_listing_excludes_commits_the_target_remote_already_has() {
    // 回归：曾经写死 `--remotes=origin`，推送到 upstream 时会把目标远端已有的提交
    // 也列进预览，用户看到的「待推送内容」与实际推送范围不一致。
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let head = repo.commit("second commit");
    repo.add_bare_remote("origin");
    repo.add_bare_remote("upstream");
    // upstream 已经拥有全部历史，origin 还是空的。
    git(&repo.root, &["push", "upstream", "main"]);

    let on_origin = list_commits(&repo.root, "origin", ZERO_OID, &head).expect("list commits");
    assert_eq!(on_origin.len(), 2, "origin 没有任何提交，应全部列为待推送");

    let on_upstream = list_commits(&repo.root, "upstream", ZERO_OID, &head).expect("list commits");
    assert!(
        on_upstream.is_empty(),
        "upstream 上已有的提交不得再出现在待推送列表: {on_upstream:?}"
    );
}

#[test]
fn rejects_malformed_oids_before_running_git() {
    let repo = TestRepo::new();
    repo.commit("initial commit");

    assert!(matches!(
        list_commits(&repo.root, "origin", ZERO_OID, "not-an-oid"),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        list_commits(&repo.root, "origin", "not-an-oid", OID_B),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn detects_whether_one_commit_is_an_ancestor_of_another() {
    let repo = TestRepo::new();
    let base = repo.commit("base commit");
    let next = repo.commit("next commit");

    assert!(is_ancestor(&repo.root, &base, &next).expect("ancestry should resolve"));
    assert!(!is_ancestor(&repo.root, &next, &base).expect("ancestry should resolve"));
    // 对象不存在时 Git 无法给出结论，必须报错而不是猜一个答案。
    assert!(matches!(
        is_ancestor(&repo.root, OID_A, &next),
        Err(GitGuardError::Internal(_))
    ));
    assert!(matches!(
        is_ancestor(&repo.root, "not-an-oid", &next),
        Err(GitGuardError::InvalidInput(_))
    ));
}

#[test]
fn flags_only_non_fast_forward_updates_as_history_rewrites() {
    let repo = TestRepo::new();
    let base = repo.commit("base commit");
    // 从 base 分叉出另一条历史，模拟远端已有本地没有的提交。
    git(&repo.root, &["checkout", "-b", "remote-only", &base]);
    let remote = repo.commit("remote only commit");
    git(&repo.root, &["checkout", "main"]);
    let local = repo.commit("local only commit");

    let fast_forward = RefUpdate {
        local_ref: "refs/heads/main".into(),
        local_oid: local.clone(),
        remote_ref: "refs/heads/main".into(),
        remote_oid: base.clone(),
    };
    assert!(!rewrites_remote_history(&repo.root, &fast_forward));

    let rewrite = RefUpdate {
        remote_oid: remote.clone(),
        ..fast_forward.clone()
    };
    assert!(rewrites_remote_history(&repo.root, &rewrite));

    // 新建与删除不会丢弃远端提交。
    let creation = RefUpdate {
        remote_oid: ZERO_OID.into(),
        ..fast_forward.clone()
    };
    assert!(!rewrites_remote_history(&repo.root, &creation));

    let deletion = RefUpdate {
        local_ref: "(delete)".into(),
        local_oid: ZERO_OID.into(),
        remote_ref: "refs/heads/main".into(),
        remote_oid: remote,
    };
    assert!(!rewrites_remote_history(&repo.root, &deletion));
}

#[test]
fn treats_every_tag_update_as_a_history_rewrite() {
    // annotated tag 会被 peel 成 commit：只比祖先关系时，「把 tag 强移到后代」
    // 会被误判为快进。tag 更新一定会替换远端对象，必须提示改写。
    let repo = TestRepo::new();
    let base = repo.commit("base commit");
    let next = repo.commit("next commit");
    git(&repo.root, &["tag", "-a", "v1", "-m", "v1", &base]);
    git(&repo.root, &["tag", "-a", "v2", "-m", "v2", &next]);
    let old = git_stdout(&repo.root, &["rev-parse", "refs/tags/v1"])
        .trim()
        .to_owned();
    let new = git_stdout(&repo.root, &["rev-parse", "refs/tags/v2"])
        .trim()
        .to_owned();
    assert!(
        is_ancestor(&repo.root, &old, &new).expect("tags should peel to commits"),
        "前提：两个 tag 指向的 commit 是祖先关系"
    );

    let update = RefUpdate {
        local_ref: "refs/tags/v2".into(),
        local_oid: new,
        remote_ref: "refs/tags/v2".into(),
        remote_oid: old,
    };
    assert!(rewrites_remote_history(&repo.root, &update));
}

#[test]
fn unknown_ancestry_is_treated_as_a_rewrite_risk() {
    // 远端 OID 在本地缺失时无法判断，用于展示时按「可能改写」处理。
    let repo = TestRepo::new();
    let head = repo.commit("initial commit");
    let update = RefUpdate {
        local_ref: "refs/heads/main".into(),
        local_oid: head,
        remote_ref: "refs/heads/main".into(),
        remote_oid: OID_A.into(),
    };

    assert!(rewrites_remote_history(&repo.root, &update));
}

#[test]
fn collect_committer_emails_returns_sorted_distinct_emails() {
    let repo = TestRepo::new();
    repo.add_bare_origin();
    commit_as(&repo, "first", "Alice@Example.com");
    commit_as(&repo, "second", "bob@example.com");
    let head = git_stdout(&repo.root, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();

    let updates = [ref_update("refs/heads/main", &head)];
    let emails = collect_committer_emails(&repo.root, "origin", &updates).expect("collect emails");
    assert_eq!(
        emails,
        vec![
            "alice@example.com".to_string(),
            "bob@example.com".to_string()
        ],
        "应去重、trim 并小写归一化后排序"
    );
}

#[test]
fn collect_committer_emails_skips_deletions_and_reports_errors_for_bad_oids() {
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let deletion = RefUpdate {
        local_ref: "(delete)".into(),
        local_oid: ZERO_OID.into(),
        remote_ref: "refs/heads/main".into(),
        remote_oid: OID_A.into(),
    };
    assert!(collect_committer_emails(&repo.root, "origin", &[deletion])
        .expect("deletion has no new content")
        .is_empty());

    // 非法 local OID 在调用 Git 前就被拒绝。
    let bad = ref_update("refs/heads/main", "not-an-oid");
    assert!(matches!(
        collect_committer_emails(&repo.root, "origin", &[bad]),
        Err(GitGuardError::InvalidInput(_))
    ));
}
