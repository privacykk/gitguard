use crate::test_support::{git, TestRepo};

use super::*;

#[test]
fn lists_remotes_with_their_push_urls() {
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let origin = repo.add_bare_origin();
    let upstream = repo.add_bare_remote("upstream");

    let remotes = list_remotes(&repo.root).expect("list remotes");
    assert_eq!(remotes.len(), 2);
    let find = |name: &str| remotes.iter().find(|remote| remote.name == name).cloned();
    let origin_path = origin.to_str().expect("UTF-8 path").to_owned();
    let upstream_path = upstream.to_str().expect("UTF-8 path").to_owned();
    assert_eq!(find("origin").map(|remote| remote.url), Some(origin_path));
    assert_eq!(
        find("upstream").map(|remote| remote.url),
        Some(upstream_path.clone())
    );
    // 没单独配 pushurl 时，拉取地址不重复记录。
    assert_eq!(find("upstream").and_then(|remote| remote.fetch_url), None);

    // 给 upstream 配一个只读的推送地址：两个 URL 必须分开报出。
    git(
        &repo.root,
        &[
            "remote",
            "set-url",
            "--push",
            "upstream",
            "https://example.invalid/mirror.git",
        ],
    );
    let remotes = list_remotes(&repo.root).expect("list remotes after pushurl");
    let upstream = remotes
        .iter()
        .find(|remote| remote.name == "upstream")
        .expect("upstream should be listed");
    assert_eq!(
        upstream.url, "https://example.invalid/mirror.git",
        "url 字段始终是推送地址"
    );
    assert_eq!(upstream.fetch_url.as_deref(), Some(upstream_path.as_str()));
}

#[test]
fn push_url_returns_none_for_missing_remote_and_rejects_bad_names() {
    let repo = TestRepo::new();
    repo.commit("initial commit");
    let origin = repo.add_bare_origin();

    assert_eq!(
        push_url(&repo.root, "origin").expect("read origin url"),
        Some(origin.to_str().expect("UTF-8 path").to_owned())
    );
    assert_eq!(
        push_url(&repo.root, "nope").expect("missing remote is not an error"),
        None
    );
    assert!(matches!(
        push_url(&repo.root, "--help"),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(matches!(
        push_url(&repo.root, "has space"),
        Err(GitGuardError::InvalidInput(_))
    ));
}
