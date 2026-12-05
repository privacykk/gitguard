use std::fs;
use std::sync::Arc;

use gitguard_ipc::IpcServer;

use crate::common::{
    git, shell_quote, short_isolated_home, try_git, ConfirmingHandler, GitFixture,
    REGISTERED_REPOSITORY_ID,
};

#[test]
fn allow_policy_completes_a_real_push() {
    // allow 时 push 应成功，且远端 ref 与本地指向同一个 OID。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    let output = fixture.push(&["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "allow push failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn deny_policy_blocks_push_and_preserves_remote_ref() {
    // 明确拒绝：push 必须失败，且远端 ref 保持原样。
    GitFixture::new().assert_push_blocked_without_ref_change("deny");
}

#[test]
fn confirmation_without_a_service_blocks_push_and_preserves_remote_ref() {
    // 原型模式只输出策略判断，没有任何人可以回答确认，因此必然 fail-closed。
    GitFixture::new().assert_push_blocked_without_ref_change("confirm");
}

#[test]
fn unavailable_policy_blocks_push_and_preserves_remote_ref() {
    // 策略故障时必须 fail-closed，不能静默放行。
    GitFixture::new().assert_push_blocked_without_ref_change("unavailable");
}

#[test]
fn multiple_refs_are_all_pushed() {
    // 一次 push 多个 ref，每个远端 ref 都要与本地一致。
    let fixture = GitFixture::new();
    git(&fixture.work, &["branch", "feature"]);
    fixture.install_policy("allow");
    let output = fixture.push(&["push", "origin", "main", "feature"]);
    assert!(
        output.status.success(),
        "multi-ref push failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for reference in ["refs/heads/main", "refs/heads/feature"] {
        assert_eq!(
            fixture.remote_oid(reference),
            git(&fixture.work, &["rev-parse", reference]).stdout
        );
    }
}

#[test]
fn branch_creation_and_deletion_work_with_real_git() {
    // `:topic` 是 Git 删除远端分支的写法；新建与删除两种形态都要能通过 Hook。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    git(&fixture.work, &["branch", "topic"]);
    assert!(fixture.push(&["push", "origin", "topic"]).status.success());
    fixture.remote_oid("refs/heads/topic");
    assert!(fixture.push(&["push", "origin", ":topic"]).status.success());
    assert!(!try_git(
        &fixture.remote,
        &["show-ref", "--verify", "refs/heads/topic"]
    )
    .status
    .success());
}

#[test]
fn missing_cli_blocks_push_and_preserves_remote_ref() {
    // Hook 指向不存在的二进制时，Git 因 Hook 非零退出而阻断 push。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let before = fixture.remote_oid("refs/heads/main");
    fixture.commit_change("missing CLI must fail closed\n");
    let missing = shell_quote(&fixture.work.join("does-not-exist/gitguard"));
    fixture.install_hook(&format!(
        "#!/bin/sh\nexec {missing} hook pre-push --policy allow \"$@\"\n"
    ));
    assert!(!fixture.push(&["push", "origin", "main"]).status.success());
    assert_eq!(fixture.remote_oid("refs/heads/main"), before);
}

#[test]
fn hook_execution_failure_blocks_push_and_preserves_remote_ref() {
    // Hook 自身退出 42（未明确放行）也必须阻断 push。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let before = fixture.remote_oid("refs/heads/main");
    fixture.commit_change("failed hook must fail closed\n");
    fixture.install_hook("#!/bin/sh\nexit 42\n");
    assert!(!fixture.push(&["push", "origin", "main"]).status.success());
    assert_eq!(fixture.remote_oid("refs/heads/main"), before);
}

#[test]
fn real_mode_exits_with_ipc_error_when_no_desktop_app_is_running() {
    // 配置要求确认，但隔离的 HOME 里没有 socket：必须以 IPC 错误（7）退出。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    // 保护是逐仓库显式开启的；这里显式写入一条启用保护的记录。
    fixture.write_config(&home, true);
    let local = git(&fixture.work, &["rev-parse", "HEAD"]).stdout;
    let local = String::from_utf8(local)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );

    let output = fixture.run_cli(
        &home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(7),
        "桌面端未运行时应固定退出码 7，实际: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("IPC error"));
}

#[test]
fn real_mode_writes_redacted_audit_events_when_ipc_fails() {
    // 请求创建与最终失败都要落盘；remote URL 里的凭据不得进入审计文件。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    let local = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );

    let output = fixture.run_cli(
        &home,
        &[
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            "https://user:super-secret@example.com/team/repo.git",
        ],
        &stdin,
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(7),
        "IPC 失败仍应固定退出码 7: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let events = fixture.audit_events(&home);
    assert_eq!(events.len(), 2, "应记录请求创建与失败两条事件: {events:?}");
    assert_eq!(events[0]["event"], "request_created");
    assert_eq!(events[0]["result"], "pending");
    assert_eq!(events[0]["channel"], "desktop");
    assert_eq!(events[0]["reason_code"], "confirmation_required");
    assert_eq!(events[0]["repository_id"], REGISTERED_REPOSITORY_ID);
    assert_eq!(events[1]["event"], "failure");
    assert_eq!(events[1]["result"], "rejected");
    assert_eq!(events[1]["reason_code"], "ipc_unavailable");
    assert_eq!(
        events[0]["remote_url"],
        "https://***@example.com/team/repo.git"
    );

    let raw = fs::read_to_string(fixture.audit_path(&home)).expect("read audit log");
    assert!(!raw.contains("super-secret"), "审计文件不得包含密码: {raw}");
}

#[test]
fn audit_write_failure_does_not_change_the_exit_code() {
    // 审计写入失败只能记录错误，不能把「拒绝」改成「放行」，也不能改写退出码。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    // 用同名目录占住审计文件，追加一定失败。
    fs::create_dir_all(fixture.audit_path(&home)).expect("create blocking directory");

    let local = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );
    let output = fixture.run_cli(
        &home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(7),
        "审计失败不得改变推送结果: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("could not write the audit record"),
        "应只写一行审计错误提示: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn real_mode_blocks_push_when_the_desktop_app_is_not_running() {
    // 端到端：Hook 拦截 → IPC 失败 → Git 终止 push，且远端 ref 从未被创建。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "没有确认服务时 push 不得成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_blocks_push_when_the_hook_record_is_missing() {
    // 回归：配置文件被删除或回滚后，仓库里的 Hook 仍在。脚本带着仓库 id，
    // 但配置里找不到对应记录 —— 无法判断用户原本的开关，所以必须拒绝静默放行：
    // 没有确认服务时 push 直接失败，远端不会留下 ref。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "记录丢失时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_blocks_push_when_the_hook_id_does_not_match_the_record() {
    // 记录还在、但 id 对不上（配置回滚、仓库被复制）：同样按记录丢失处理，
    // 不能因为「路径还在配置里」就沿用那条记录的开关。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, false);
    fixture.install_real_hook_with_id("11111111-1111-4111-8111-111111111111");

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "id 不匹配时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_allows_a_legacy_hook_without_a_record_to_fall_back_to_the_global_default() {
    // 已知残余路径：升级前写出的脚本不带仓库 id，又恰好丢了配置记录时，
    // 只能回落到全局开关（默认关闭），这是 docs/SECURITY.md 记录的削弱点。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.install_legacy_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "旧版脚本只能回落到全局默认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn real_mode_allows_push_when_protection_is_disabled_for_the_repository() {
    // 仓库级关闭保护后，Hook 直接放行，不依赖桌面端是否运行。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, false);
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "关闭保护后 push 应成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn identity_config_mismatch_is_a_warning_line_and_not_a_decision() {
    // 回归：身份配置诊断只多一行警告。该确认的仍然只因为「没有确认服务」而失败，
    // 不能把警告当成拒绝理由，也不能反过来把拒绝变成放行。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    // 仓库本地 `user.email` 是 gitguard@example.invalid，绑定的身份是另一个邮箱。
    fixture.write_config_with_bound_identity(&home, true, "someone-else@example.invalid");
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "没有确认服务时 push 不得成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("[identity_config_mismatch]"),
        "应多一行身份配置警告: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );

    // 同一个仓库、同一个不一致的绑定，只把保护关掉：结果必须还是放行。
    fixture.write_config_with_bound_identity(&home, false, "someone-else@example.invalid");
    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "警告不得把放行改成拒绝: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn legacy_controlled_push_marker_no_longer_bypasses_confirmation() {
    // 回归：该标记曾是 CLI 里的静默放行开关，与 Hook 脚本里的同类判断构成两处绕过。
    // 现在放行只来自确认流程本身：设置它不得改变结果，也不能在远端留下 ref。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();

    let output = fixture.push_with_env(
        &home,
        &["push", "origin", "main"],
        &[("GITGUARD_CONTROLLED_PUSH", "1")],
    );

    assert!(
        !output.status.success(),
        "设置旧版标记不得让 push 通过: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn confirmed_non_fast_forward_update_exits_zero_without_pushing() {
    // 回归：风险标记只用于展示，不得改变结论。非快进更新在用户确认后仍
    // 必须返回 0，由原来的 git push 完成推送；CLI 自己不得执行 push。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);

    // 先建立远端基线，再让远端多出一个本地没有的提交。
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let base = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    fixture.commit_change("remote only change\n");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let remote = String::from_utf8(git(&fixture.remote, &["rev-parse", "refs/heads/main"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    git(&fixture.work, &["reset", "--hard", &base]);

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!("refs/heads/main {base} refs/heads/main {remote}\n");
    let output = fixture.run_cli(
        home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "确认后应固定退出码 0，实际: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("confirmed"));
    // CLI 只返回 0，不自己 push：远端必须仍停在确认时的 OID。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        format!("{remote}\n").as_bytes()
    );

    // 确认路径同样要落盘：请求创建 + 用户确认（allowed）。
    let events = fixture.audit_events(home);
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "request_created"),
        "应记录请求创建: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "confirmed" && event["result"] == "allowed"),
        "应记录确认与放行结果: {events:?}"
    );

    drop(server);
}

#[test]
fn confirmed_force_push_updates_the_remote() {
    // 端到端：真实 `git push --force` → Hook 请求确认 → 桩服务返回 Confirmed
    // → CLI 返回 0 → 原 git push 完成唯一一次推送。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);

    // 先用调试模式建立远端基线，再让远端领先于本地。
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let base = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    fixture.commit_change("remote only change\n");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    git(&fixture.work, &["reset", "--hard", &base]);

    fixture.install_real_hook();
    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "--force", "origin", "main"]);

    assert!(
        output.status.success(),
        "确认后的强制推送应成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 推送由原 git push 完成：远端 ref 变为确认时的本地 OID。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        format!("{base}\n").as_bytes()
    );

    drop(server);
}
