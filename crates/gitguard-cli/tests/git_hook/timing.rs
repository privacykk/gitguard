use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use gitguard_ipc::IpcServer;

use crate::common::{
    git, short_isolated_home, try_git, ConfirmingHandler, FailingHandler, GitFixture,
    SlowConfirmingHandler, REGISTERED_REPOSITORY_ID,
};

#[test]
fn desktop_error_decision_blocks_push_and_preserves_remote_ref() {
    // BUG-26 时序：预览列不出提交（例如浅克隆缺历史、对象丢失）时，真实桌面端回 `Error`；
    // CLI 必须按拒绝处理，远端 ref 保持原样。退出码固定为 6——与终端通道
    // 「列不出提交」的映射一致（终端侧由 lib.rs 的
    // `commit_list_failure_maps_to_the_documented_internal_exit_code` 覆盖），
    // 见 `docs/ARCHITECTURE.md` 的「错误边界」。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(FailingHandler))
        .expect("start the failing stub IPC server");
    let stdin = format!(
        "refs/heads/main {head} refs/heads/main {}\n",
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
        Some(6),
        "桌面端回答 Error（列不出提交）时必须按内部错误拒绝: {}",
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

    drop(server);
}

#[test]
fn concurrent_pushes_from_two_repositories_are_isolated() {
    // M7 时序：两个仓库同时请求确认，传输层按连接隔离处理：两个都拿到
    // 自己的响应、都退出 0，而不是串会话或互相阻塞。
    let first = GitFixture::new();
    let second = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    first.write_config(home, true);
    second.write_config(home, true);

    let handler = Arc::new(SlowConfirmingHandler {
        calls: AtomicUsize::new(0),
    });
    let server = IpcServer::start(first.socket_path(home), Arc::clone(&handler))
        .expect("start the slow stub IPC server");

    let head_of = |fixture: &GitFixture| {
        String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
            .expect("UTF-8 oid")
            .trim()
            .to_owned()
    };
    let spawn_cli = |fixture: &GitFixture| {
        let head = head_of(fixture);
        let stdin = format!(
            "refs/heads/main {head} refs/heads/main {}\n",
            "0".repeat(40)
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_gitguard"))
            .args([
                "hook",
                "pre-push",
                "--repository-id",
                REGISTERED_REPOSITORY_ID,
                "origin",
                fixture.remote.to_str().expect("UTF-8 remote path"),
            ])
            .current_dir(&fixture.work)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            // CLI 派生的 git 子进程也要拿到同一套隔离（AGENTS.md §7）。
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn gitguard");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(stdin.as_bytes())
            .expect("write stdin");
        child
    };

    let child_a = spawn_cli(&first);
    let child_b = spawn_cli(&second);
    let a = child_a.wait_with_output().expect("wait first");
    let b = child_b.wait_with_output().expect("wait second");

    assert_eq!(
        a.status.code(),
        Some(0),
        "第一个仓库应确认放行: {}",
        String::from_utf8_lossy(&a.stderr)
    );
    assert_eq!(
        b.status.code(),
        Some(0),
        "第二个仓库应确认放行: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert_eq!(handler.calls.load(std::sync::atomic::Ordering::Relaxed), 2);

    drop(server);
}

#[test]
fn desktop_crash_mid_request_exits_with_an_ipc_error() {
    // M7 时序：请求在等待确认时服务进程消失（崩溃/被停）：连接关闭不是确认，
    // CLI 必须以 IPC 错误（7）退出，远端 ref 保持未创建。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!(
        "refs/heads/main {head} refs/heads/main {}\n",
        "0".repeat(40)
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_gitguard"))
        .args([
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ])
        .current_dir(&fixture.work)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        // CLI 派生的 git 子进程也要拿到同一套隔离（AGENTS.md §7）。
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gitguard");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");

    drop(server);
    let output = child
        .wait_with_output()
        .expect("wait for the crashed service");
    assert_eq!(
        output.status.code(),
        Some(7),
        "服务消失必须按 IPC 错误退出: {}",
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
