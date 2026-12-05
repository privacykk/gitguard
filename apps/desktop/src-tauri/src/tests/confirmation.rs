//! 待确认请求：视图契约、确认/取消、截止时间与 yes 校验。

use std::time::Instant;

use super::*;

#[test]
fn confirmation_view_serializes_commit_fields_for_the_frontend_contract() {
    // 前端按 camelCase 校验待确认请求（`shortSha`）。字段名一旦不一致，
    // 前端会把请求当成「没有待确认请求」而静默忽略，Hook 只能等到超时——
    // 用户看到的现象就是「git push 没有任何反应」。
    let view = PushConfirmationView {
        request_id: "request-1".into(),
        repository_path: "/tmp/repo".into(),
        remote_name: "origin".into(),
        remote_url: "git@example.com:team/project.git".into(),
        refs: vec![RefPreviewView {
            local_ref: "refs/heads/main".into(),
            remote_ref: "refs/heads/main".into(),
            kind: "update",
            commits: vec![CommitInfo {
                sha: "a".repeat(40),
                short_sha: "aaaaaaa".into(),
                author: "Ada".into(),
                timestamp: "2026-10-24T09:30:00+08:00".into(),
                subject: "feat: first".into(),
            }],
        }],
        timeout_seconds: 180,
        received_at_epoch_secs: 1_760_000_000,
    };

    let json = serde_json::to_value(&view).expect("the view should serialize to JSON");
    let commit = &json["refs"][0]["commits"][0];
    assert_eq!(commit["shortSha"], "aaaaaaa");
    assert!(
        commit.get("short_sha").is_none(),
        "前端不认 snake_case 字段名"
    );
    assert_eq!(json["requestId"], "request-1");
    assert_eq!(json["refs"][0]["localRef"], "refs/heads/main");
}

#[test]
fn confirming_without_a_pending_request_fails() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);

    assert!(matches!(
        state.confirm_push("unknown-request", "yes"),
        Err(ConfirmationError::NoPendingRequest)
    ));
    assert!(!state.cancel_push("unknown-request"));
}

#[test]
fn confirming_after_the_deadline_is_refused() {
    // 回归：CLI 已在自己的超时边界放弃等待时，桌面端不能再回「已确认」，
    // 否则界面提示「原 git push 将继续」，而实际推送早已被拒绝。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let decisions = insert_pending(&state, SystemTime::now() - Duration::from_millis(1));

    assert!(matches!(
        state.confirm_push("request-1", "yes"),
        Err(ConfirmationError::NoPendingRequest)
    ));
    // 仍在等待的 Hook 必须收到明确的超时，而不是被静默丢弃。
    assert_eq!(decisions.try_recv(), Ok(ConfirmationDecision::Timeout));
    assert!(lock(&state.pending).is_none(), "过期请求必须被清理");
}

#[test]
fn the_desktop_stops_waiting_before_the_cli_gives_up() {
    // 桌面端的等待时长必须小于 CLI 的超时，回执才来得及送回仍活着的 Hook。
    for seconds in [MIN_TIMEOUT_SECONDS, 60, MAX_TIMEOUT_SECONDS] {
        let budget = confirmation_wait_budget(seconds);
        assert!(
            budget < Duration::from_secs(seconds),
            "{seconds}s 的等待预算必须小于配置值"
        );
        assert!(budget >= MIN_CONFIRMATION_WAIT);
    }
}

#[test]
fn the_confirmation_budget_is_anchored_at_the_entry_time() {
    // 预览构建的时间从同一份预算里扣：剩余秒数只会变少，扣成 0 不 panic。
    let started = SystemTime::now();
    let deadline = started + confirmation_wait_budget(60);

    assert_eq!(remaining_timeout_seconds(deadline, started), 59);
    assert_eq!(
        remaining_timeout_seconds(deadline, started + Duration::from_secs(10)),
        49
    );
    assert_eq!(
        remaining_timeout_seconds(deadline, started + Duration::from_secs(61)),
        0,
        "预算用完后应显示 0（前端据此禁用确认按钮）"
    );
}

#[test]
fn a_preview_slower_than_the_budget_can_no_longer_be_confirmed() {
    // BUG-07 回归：截止时间必须从 `handle_push_request` 的入口时刻起算。
    // 预览构建（逐 ref 起 Git 进程）把预算耗光后，请求应当已经过期；
    // 若截止时间退回到「构建完成之后」起算，下面的轮询就能把迟到的确认塞进去，
    // 响应会变成 Confirmed——正是「界面说已确认、实际推送被 Hook 拒绝」。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = Arc::new(temp_state(&temp));
    state
        .set_timeout(MIN_TIMEOUT_SECONDS)
        .expect("set the minimum timeout");
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "GitGuard Test"]);
    git(
        &repo.root,
        &["config", "user.email", "gitguard@example.invalid"],
    );
    let base = commit(&repo, "base commit");
    let tip = commit(&repo, "preview commit");
    let update = gitguard_core::RefUpdate {
        local_ref: "refs/heads/main".into(),
        local_oid: tip,
        remote_ref: "refs/heads/main".into(),
        remote_oid: base,
    };
    let budget = confirmation_wait_budget(MIN_TIMEOUT_SECONDS);

    // 预览耗时取决于机器速度：不断加倍 ref 数量，直到构建稳定超过预算。
    let mut updates = vec![update; 64];
    loop {
        let request = preview_request(
            &repo.root,
            "origin",
            "file:///tmp/remote.git",
            updates.clone(),
        );
        let started = Instant::now();
        state
            .build_view(&request, MIN_TIMEOUT_SECONDS, now_epoch_secs())
            .expect("preview should build");
        // 多留一段余量：场景里那次构建即使更快，也必须仍然超过预算。
        if started.elapsed() > budget + Duration::from_millis(300) {
            break;
        }
        assert!(
            updates.len() < 4096,
            "预览构建耗时无法稳定超过确认预算，测试前提不成立"
        );
        let mut grown = updates.clone();
        grown.extend(updates.iter().cloned());
        updates = grown;
    }

    // 场景里再用两倍的 ref：构建耗时约翻倍，机器负载波动（其它测试并行跑）
    // 不足以把请求变回「还来得及确认」，避免这个用例偶发误报。
    let mut scenario_updates = updates.clone();
    scenario_updates.extend(updates.iter().cloned());
    let request = preview_request(
        &repo.root,
        "origin",
        "file:///tmp/remote.git",
        scenario_updates,
    );
    let (done_tx, done_rx) = mpsc::channel();
    let worker_state = Arc::clone(&state);
    let worker = std::thread::spawn(move || {
        let response = worker_state.handle_push_request(request);
        let _ = done_tx.send(response);
    });

    // 模拟一次「还来得及」的确认：只取走请求并回 Confirmed，不跑 ref 校验
    // （本用例只验证截止时间；ref 校验在单独用例里覆盖）。直接投递能避免
    // 确认路径自身的 Git 进程耗时影响判定。
    let mut confirmed_while_waiting = false;
    let mut response = None;
    for _ in 0..2000 {
        let alive = lock(&state.pending).as_ref().and_then(|pending| {
            let remaining = pending
                .deadline
                .duration_since(SystemTime::now())
                .unwrap_or(Duration::ZERO);
            if remaining > Duration::from_millis(150) {
                Some(pending.view.request_id.clone())
            } else {
                None
            }
        });
        if let Some(request_id) = alive {
            if let Some(pending) = state.take_pending(&request_id) {
                confirmed_while_waiting = pending
                    .decision_tx
                    .send(ConfirmationDecision::Confirmed)
                    .is_ok()
                    || confirmed_while_waiting;
            }
        }
        match done_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(value) => {
                response = Some(value);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the IPC handler stopped without a response");
            }
        }
    }
    worker.join().expect("join the IPC handler");
    let response = response.expect("the IPC handler must answer within the test budget");
    assert!(
        !confirmed_while_waiting,
        "预览耗光预算后，请求不能还带着未来的截止时间等着被确认"
    );
    assert_eq!(
        response.decision,
        ConfirmationDecision::Timeout,
        "预览耗光预算后，迟到的确认不能变成 Confirmed"
    );
    assert!(lock(&state.pending).is_none(), "超时请求必须被清理");
}

#[test]
fn confirmation_requires_the_exact_typed_yes_text() {
    // BUG-08：前端按钮只是交互提示；Rust 侧必须自己校验手输文本。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let decisions = insert_pending(&state, SystemTime::now() + Duration::from_secs(5));

    for text in ["", "y", "YES", "Yes", "no", "yes please"] {
        assert!(
            matches!(
                state.confirm_push("request-1", text),
                Err(ConfirmationError::InvalidText)
            ),
            "{text:?} 不应被当成确认"
        );
    }
    // 文本不对时请求必须保留，也不能给 Hook 任何决定。
    assert!(lock(&state.pending).is_some());
    assert!(decisions.try_recv().is_err());

    state
        .confirm_push("request-1", "  yes\n")
        .expect("trim 后等于 yes 才确认");
    assert_eq!(decisions.try_recv(), Ok(ConfirmationDecision::Confirmed));
    assert!(lock(&state.pending).is_none(), "确认后请求必须被消费");
}

#[test]
fn confirmation_error_codes_stay_stable() {
    assert_eq!(
        confirmation_error_code(ConfirmationError::NoPendingRequest),
        ERROR_NO_PENDING_REQUEST
    );
    assert_eq!(
        confirmation_error_code(ConfirmationError::InvalidText),
        ERROR_REQUEST_INVALID
    );
    assert_eq!(
        confirmation_error_code(ConfirmationError::RefChanged(GitGuardError::InvalidInput(
            "refs changed".into()
        ))),
        ERROR_REQUEST_INVALID
    );
    assert!(confirmation_text_is_yes("yes"));
    assert!(confirmation_text_is_yes("yes\n"));
    assert!(!confirmation_text_is_yes("y"));
    assert!(!confirmation_text_is_yes(""));
    assert!(!confirmation_text_is_yes("YES"));
}

#[test]
fn confirming_revalidates_the_refs_before_allowing_the_push() {
    // 带 yes 还不够：确认时 ref 必须仍指向请求里的 OID。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let repo = TestRepo::new();
    git(&repo.root, &["config", "user.name", "GitGuard Test"]);
    git(
        &repo.root,
        &["config", "user.email", "gitguard@example.invalid"],
    );
    let base = commit(&repo, "base commit");
    let tip = commit(&repo, "tip commit");
    let request = preview_request(
        &repo.root,
        "origin",
        "git@example.com:team/project.git",
        vec![gitguard_core::RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: tip.clone(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: base.clone(),
        }],
    );
    let decisions =
        insert_pending_request(&state, request, SystemTime::now() + Duration::from_secs(5));
    state
        .confirm_push("request-1", "yes")
        .expect("ref 未变时应确认");
    assert_eq!(decisions.try_recv(), Ok(ConfirmationDecision::Confirmed));

    // ref 已经变了（请求里的 OID 不是当前值）：必须拒绝并告诉 Hook「出错」。
    let stale = preview_request(
        &repo.root,
        "origin",
        "git@example.com:team/project.git",
        vec![gitguard_core::RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: base,
            remote_ref: "refs/heads/main".into(),
            remote_oid: tip,
        }],
    );
    let decisions =
        insert_pending_request(&state, stale, SystemTime::now() + Duration::from_secs(5));
    assert!(matches!(
        state.confirm_push("request-1", "yes"),
        Err(ConfirmationError::RefChanged(_))
    ));
    assert_eq!(decisions.try_recv(), Ok(ConfirmationDecision::Error));
}
