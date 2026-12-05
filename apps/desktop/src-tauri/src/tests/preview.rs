//! 推送预览：ref 类型判定、脱敏与提交元数据净化。

use super::*;

#[test]
fn push_preview_marks_non_fast_forward_updates_as_rewrites() {
    // 预览只负责提示风险：快进显示 update，非快进（强制更新）显示 rewrite。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "GitGuard Test"]);
    git(
        &repo.root,
        &["config", "user.email", "gitguard@example.invalid"],
    );
    let base = commit(&repo, "base commit");
    git(&repo.root, &["checkout", "-b", "remote-only", &base]);
    let remote = commit(&repo, "remote only commit");
    git(&repo.root, &["checkout", "main"]);
    let local = commit(&repo, "local only commit");

    let request = PushConfirmationRequest {
        request_id: "request-1".into(),
        repository_path: repo.root.to_string_lossy().into_owned(),
        remote_name: "origin".into(),
        remote_url: "git@example.com:team/project.git".into(),
        ref_updates: vec![
            gitguard_core::RefUpdate {
                local_ref: "refs/heads/main".into(),
                local_oid: local.clone(),
                remote_ref: "refs/heads/main".into(),
                remote_oid: remote,
            },
            gitguard_core::RefUpdate {
                local_ref: "refs/heads/topic".into(),
                // 真正的快进：远端只有 base，本地已经包含它。
                local_oid: local,
                remote_ref: "refs/heads/topic".into(),
                remote_oid: base,
            },
        ],
        timestamp_epoch_secs: 0,
    };

    let view = state
        .build_view(&request, MIN_TIMEOUT_SECONDS, now_epoch_secs())
        .expect("preview should build");
    assert_eq!(view.refs[0].kind, "rewrite");
    assert_eq!(view.refs[1].kind, "update");
}

#[test]
fn push_preview_rejects_when_shallow_history_is_missing() {
    // M7 边界：浅克隆里缺远端基线对象时，预览列不出待推送提交，
    // 必须报错拒绝而不是让用户盲签。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "GitGuard Test"]);
    git(
        &repo.root,
        &["config", "user.email", "gitguard@example.invalid"],
    );
    let bare = temp.path().join("remote.git");
    git(
        &repo.root,
        &["init", "--bare", bare.to_str().expect("UTF-8 remote path")],
    );
    git(
        &repo.root,
        &[
            "remote",
            "add",
            "origin",
            bare.to_str().expect("UTF-8 remote path"),
        ],
    );
    commit(&repo, "initial commit");
    git(&repo.root, &["push", "origin", "main"]);
    // 先建浅克隆（graft 在当时的远端尖端），再让远端前进：
    // 新的远端基线落在 graft 之前，浅仓库里没有这个对象。
    git(
        temp.path(),
        &[
            "clone",
            "--depth",
            "1",
            format!("file://{}", bare.to_str().expect("UTF-8 remote path")).as_str(),
            "shallow",
        ],
    );
    let shallow = temp.path().join("shallow");
    fs::write(shallow.join("file.txt"), "shallow change\n").expect("write shallow change");
    git(&shallow, &["add", "file.txt"]);
    git(&shallow, &["commit", "-m", "shallow change"]);
    commit(&repo, "remote advanced after clone");
    git(&repo.root, &["push", "origin", "main"]);
    let remote_tip = git_stdout(&bare, &["rev-parse", "refs/heads/main"])
        .trim()
        .to_owned();
    let local = git_stdout(&shallow, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();

    let request = PushConfirmationRequest {
        request_id: "request-shallow".into(),
        repository_path: shallow.to_string_lossy().into_owned(),
        remote_name: "origin".into(),
        remote_url: "file:///tmp/remote.git".into(),
        ref_updates: vec![gitguard_core::RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: local,
            remote_ref: "refs/heads/main".into(),
            remote_oid: remote_tip,
        }],
        timestamp_epoch_secs: 0,
    };
    let error = state
        .build_view(&request, MIN_TIMEOUT_SECONDS, now_epoch_secs())
        .expect_err("missing history must not produce a preview");
    assert!(matches!(error, GitGuardError::Internal(_)));
}

#[test]
fn push_preview_redacts_credentials_in_the_remote_url() {
    // 安全红线：`git push https://user:token@host/repo.git` 时确认弹窗不能
    // 把 userinfo 明文摆出来——同一 URL 在终端通道与审计落盘都已脱敏。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let request = preview_request(
        Path::new("/tmp/example-repository"),
        "origin",
        "https://user:secrettoken@example.com/team/repo.git",
        Vec::new(),
    );

    let view = state
        .build_view(&request, MIN_TIMEOUT_SECONDS, now_epoch_secs())
        .expect("preview should build");

    assert_eq!(view.remote_url, "https://***@example.com/team/repo.git");
    assert!(!view.remote_url.contains("user"));
    assert!(!view.remote_url.contains("secrettoken"));
}

#[test]
fn push_preview_sanitizes_commit_metadata_and_the_remote_name() {
    // bidi override 可以让安全决策界面「看起来」在推别的东西，而用户正是
    // 基于这些文字手输 yes；控制字符与 ANSI 同样要在展示前滤掉。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "Ada\u{202e}"]);
    git(
        &repo.root,
        &["config", "user.email", "gitguard@example.invalid"],
    );
    let base = commit(&repo, "base commit");
    let subject = "feat: \u{202e}kcatta\x1b[31m";
    let tip = commit(&repo, subject);
    let remote_name = "ori\u{202e}gin\x1b[0m";
    let request = preview_request(
        &repo.root,
        remote_name,
        "git@example.com:team/project.git",
        vec![gitguard_core::RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: tip,
            remote_ref: "refs/heads/main".into(),
            remote_oid: base,
        }],
    );

    let view = state
        .build_view(&request, MIN_TIMEOUT_SECONDS, now_epoch_secs())
        .expect("preview should build");

    assert_eq!(view.remote_name, gitguard_audit::sanitize_text(remote_name));
    let commit = &view.refs[0].commits[0];
    assert_eq!(commit.subject, gitguard_audit::sanitize_text(subject));
    assert_eq!(commit.author, gitguard_audit::sanitize_text("Ada\u{202e}"));
    for value in [&view.remote_name, &commit.subject, &commit.author] {
        assert!(
            !value.chars().any(|character| character.is_control()
                || ('\u{202a}'..='\u{202e}').contains(&character)),
            "确认界面展示前必须滤除控制字符与 bidi 控制符: {value:?}"
        );
    }
}
