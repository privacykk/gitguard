use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use gitguard_ipc::IpcServer;

use crate::common::{
    git, run_cli_in, shell_quote, short_isolated_home, try_git, ConfirmingHandler,
    CountingConfirmingHandler, GitFixture, REGISTERED_REPOSITORY_ID,
};

#[test]
fn separate_pushurl_is_what_gets_compared_against_the_snapshot() {
    // M7 边界：remote 的 fetch 与 push 地址分离时，Hook 收到的是 push URL，
    // 快照比较也必须以 push URL 为准；真实 push 落在推送目的地。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    // fetch 与 push 地址分离：push 保持为原 remote（推送目的地），
    // fetch 换到一个独立的空 bare，验证两边都不会被错当成对方。
    let fetch_only = fixture._temp.path().join("fetch-only.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            fetch_only.to_str().expect("UTF-8 fetch-only path"),
        ],
    );
    git(
        &fixture.work,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ],
    );
    git(
        &fixture.work,
        &[
            "remote",
            "set-url",
            "origin",
            fetch_only.to_str().expect("UTF-8 fetch-only path"),
        ],
    );
    fixture.write_config_with_snapshot(
        home,
        "origin",
        fixture.remote.to_str().expect("UTF-8 remote path"),
        true,
    );
    fixture.install_real_hook();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "快照与 push URL 一致时确认后应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 数据落在 push URL 目的地，而非 fetch URL 仓库。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
    assert!(
        !try_git(&fetch_only, &["show-ref", "--verify", "refs/heads/main"])
            .status
            .success()
    );

    drop(server);
}

/// 同一个 remote 配两个 `pushurl` 时，Git 会为每个地址各跑一次 `pre-push`，
/// 且 Hook 收到的 URL 才是本次真实目的地；快照只记录 `get-url --push` 回读的
/// 第一个地址。因此第二个地址必须按「地址已变化」要求确认，不能被静默放行。
#[test]
fn multiple_pushurls_confirm_every_destination() {
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let second = fixture._temp.path().join("second.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            second.to_str().expect("UTF-8 second path"),
        ],
    );
    let first_url = fixture.remote.to_str().expect("UTF-8 remote path");
    let second_url = second.to_str().expect("UTF-8 second path");
    // 两个 pushurl：第一个与登记快照一致，第二个不在快照里。
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", first_url],
    );
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", second_url],
    );

    // 保护开关关闭：如果只比较配置侧回读的第一个地址，第二个目的地会被直接放行。
    fixture.write_config_with_snapshot(home, "origin", first_url, false);
    fixture.install_real_hook();

    let handler = Arc::new(CountingConfirmingHandler::default());
    let server = IpcServer::start(fixture.socket_path(home), handler.clone())
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "两个目的地都确认后应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 推送确实落在两个目的地：原 remote 与第二个 pushurl 都拿到同一个 OID。
    let expected = git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout;
    assert_eq!(fixture.remote_oid("refs/heads/main"), expected);
    assert_eq!(
        git(&second, &["rev-parse", "refs/heads/main"]).stdout,
        expected
    );
    // 每个目的地各确认一次：不在快照里的地址没有被跳过。
    assert_eq!(
        handler.calls.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "只有不在快照里的目的地需要确认（第一个目的地按仓库开关放行）"
    );
    assert_eq!(
        handler.urls.lock().expect("lock confirmed urls").as_slice(),
        [second_url.to_string()],
        "确认请求必须指向本次真实目的地"
    );

    drop(server);
}

/// 不在快照里的 pushurl 排在最前、且桌面端不可用时：直接拒绝，两个远端都没有 ref。
///
/// 该用例固定「多 pushurl 不会因为第一个地址匹配快照就先推一部分」这一 fail-closed 行为。
#[test]
fn a_pushurl_outside_the_snapshot_is_rejected_without_touching_any_remote() {
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let second = fixture._temp.path().join("second.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            second.to_str().expect("UTF-8 second path"),
        ],
    );
    let first_url = fixture.remote.to_str().expect("UTF-8 remote path");
    let second_url = second.to_str().expect("UTF-8 second path");
    // 顺序反过来说：不在快照里的第二个地址排在第一位。
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", second_url],
    );
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", first_url],
    );

    fixture.write_config_with_snapshot(home, "origin", first_url, false);
    fixture.install_real_hook();

    // 没有 IPC 服务，测试进程也没有控制终端：需要确认就等于拒绝。
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "不在快照里的 pushurl 不能被静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for remote in [&fixture.remote, &second] {
        assert!(
            !try_git(remote, &["show-ref", "--verify", "refs/heads/main"])
                .status
                .success(),
            "被拒绝的 push 不得在远端留下 ref"
        );
    }
}

#[test]
fn insteadof_url_rewrite_pushes_the_resolved_destination() {
    // M7 边界：`url.<base>.insteadOf` 改写后，Hook 参数与 `remote get-url --push`
    // 都是解析后的真实地址；登记快照与之一致时确认后正常放行。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let real = fixture
        .remote
        .to_str()
        .expect("UTF-8 remote path")
        .to_owned();
    git(&fixture.work, &["config", "remote.origin.url", "alias:"]);
    git(
        &fixture.work,
        &["config", &format!("url.{real}.insteadOf"), "alias:"],
    );
    fixture.write_config_with_snapshot(home, "origin", &real, true);
    fixture.install_real_hook();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "URL rewrite 解析后的地址与快照一致时应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );

    drop(server);
}

#[test]
fn worktree_push_hits_the_shared_hook_and_fails_closed() {
    // M7 边界：linked worktree 共用主仓库的 hooks 目录，Hook 照常触发；
    // worktree 自身的根不是登记路径，落回「未登记默认要确认」，
    // 没有确认服务时拒绝，且远端 ref 未变化。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();
    let worktree = fixture._temp.path().join("wt-push");
    git(
        &fixture.work,
        &["worktree", "add", "../wt-push", "-b", "wt-branch"],
    );

    let output = Command::new("git")
        .args(["push", "origin", "wt-branch"])
        .current_dir(&worktree)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("push from worktree");

    assert!(
        !output.status.success(),
        "worktree 未登记时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/wt-branch"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn detached_head_push_is_rejected_when_the_local_ref_cannot_be_reverified() {
    // M7 边界：确认后重新校验时，本地 ref 必须还能解析到同一 OID；
    // detached HEAD（或 ref 已被移走）时重新校验失败，按拒绝处理，远端不留下 ref。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    // 未登记的 ref：本地没有 refs/heads/feature-detached，确认后的重新校验必然失败。
    git(&fixture.work, &["checkout", "--detach", &head]);

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!(
        "refs/heads/feature-detached {head} refs/heads/feature-detached {}\n",
        "0".repeat(40)
    );
    let output = fixture.run_cli(
        home,
        &[
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(3),
        "本地 ref 无法重新校验时必须拒绝: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/feature-detached"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );

    drop(server);
}

#[test]
fn shallow_clone_fast_forward_push_is_previewable_and_confirmable() {
    // M7 边界：浅克隆只截断更早的历史；远端基线正好在 graft 提交时，
    // 待推送列表与重新校验都可用，确认后正常放行（退出 0）。
    let fixture = GitFixture::new();
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let shallow = fixture._temp.path().join("shallow");
    git(
        fixture._temp.path(),
        &[
            "clone",
            "--depth",
            "1",
            format!(
                "file://{}",
                fixture.remote.to_str().expect("UTF-8 remote path")
            )
            .as_str(),
            "shallow",
        ],
    );
    fs::write(shallow.join("README.md"), "shallow change\n").expect("write shallow change");
    git(&shallow, &["add", "README.md"]);
    git(&shallow, &["commit", "-m", "shallow change"]);
    let head = String::from_utf8(git(&shallow, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let graft = String::from_utf8(git(&shallow, &["rev-parse", "HEAD~1"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!("refs/heads/main {head} refs/heads/main {graft}\n");
    let output = run_cli_in(
        &shallow,
        home,
        fixture.remote.to_str().expect("UTF-8 remote path"),
        &stdin,
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "浅克隆快进推送确认可放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    drop(server);
}

#[test]
fn direct_url_push_is_not_backed_by_the_registered_snapshot() {
    // M7 边界：`git push <URL>` 不经 remote 名，Git 把 URL 原样当成 remote 名传给 Hook；
    // 同步过快照的记录无法为这个「解析不出来的 remote 名」背书，按输入不可信要求确认——
    // 即使该仓库开关是关的也不能跳过确认，拿不到确认服务即拒绝，远端 ref 不变。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config_with_snapshot(
        home,
        "origin",
        fixture.remote.to_str().expect("UTF-8 remote path"),
        false,
    );
    fixture.install_real_hook();

    let output = fixture.push_with_home(
        home,
        &[
            "push",
            fixture.remote.to_str().expect("UTF-8 remote path"),
            "refs/heads/main:refs/heads/main",
        ],
    );
    assert!(
        !output.status.success(),
        "直接 URL 推送不得因开关关闭而跳过确认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自 GitGuard Hook 而不是 git 提前失败: {}",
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
fn shared_hooks_path_hit_by_another_repository_still_requires_confirmation() {
    // M7 边界：`core.hooksPath` 指向仓库外的共享目录，目录里的 Hook 携带仓库 A 的
    // 登记 id；仓库 B 的 push 触发同一条 Hook 时，CLI 按 id 命中 A 的记录，保护开着
    // 就照样要求确认，拿不到确认服务即拒绝，B 的远端 ref 不变。
    let registered = GitFixture::new();
    let other = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    registered.write_config(home, true);

    let shared = other._temp.path().join("shared-hooks");
    fs::create_dir_all(&shared).expect("create shared hooks directory");
    let hook = shared.join("pre-push");
    let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\nexec {binary} hook pre-push --repository-id {REGISTERED_REPOSITORY_ID} \"$@\"\n"
        ),
    )
    .expect("write shared hook");
    let mut permissions = fs::metadata(&hook)
        .expect("read shared hook metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).expect("make shared hook executable");
    git(
        &other.work,
        &[
            "config",
            "core.hooksPath",
            shared.to_str().expect("UTF-8 hooks path"),
        ],
    );

    let output = other.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "共享目录 Hook 命中受保护的登记记录时必须要求确认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自共享目录里的 GitGuard Hook: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(&other.remote, &["show-ref", "--verify", "refs/heads/main"])
            .status
            .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn committer_email_with_an_illegal_shape_cannot_be_allowed_by_a_disabled_switch() {
    // 回归：形状非法的 committer 邮箱（不含 `@`）不能当成「合法但未登记」落到开关档，
    // 否则关闭保护的仓库会把一条无法判断身份的提交直接放行。
    // 同一个仓库、同一个开关，形状合法的邮箱应当照常放行——差异只来自邮箱形状。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, false);

    // 基线：先用 allow 把远端推进到首次提交，之后待推送的只有新造的那一条。
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    fixture.install_real_hook();

    // 对照：合法但未登记的邮箱 + 保护关闭 = 放行（既有契约）。
    fixture.commit_change_with_committer("valid committer\n", "stranger@example.invalid");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "合法但未登记的邮箱在保护关闭时应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after_valid = fixture.remote_oid("refs/heads/main");

    // 现在只把 committer 邮箱换成非法形状：身份无法判断 → 强制确认 →
    // 拿不到确认服务即拒绝，远端 ref 停在上一轮的位置。
    fixture.commit_change_with_committer("illegal committer\n", "not-an-email");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "非法邮箱不得被保护开关放过去: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自 GitGuard Hook: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        after_valid,
        "被拒绝的 push 不得移动远端 ref"
    );
}
