use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gitguard_core::{ConfirmationDecision, GitGuardError};

use crate::paths::{SOCKET_DIR_MODE, SOCKET_FILE_MODE};
use crate::send_confirmation_request;
use crate::test_support::{
    sample_request, temp_socket_path, ConfirmingHandler, PanickingOnceHandler,
};

use super::*;

#[test]
fn server_creates_a_private_socket_and_removes_it_on_stop() {
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let mut server = IpcServer::start(
        socket_path.clone(),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect("the IPC server should start");

    assert!(socket_path.exists());
    assert_eq!(server.socket_path(), socket_path.as_path());
    // socket 文件本身收紧到 0600（Linux 上参与连接鉴权；macOS 上不强制，
    // 真正的边界是下面断言的 0700 目录）。
    let mode = std::fs::metadata(&socket_path)
        .expect("the socket file should have metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, SOCKET_FILE_MODE);

    server.stop();
    assert!(!socket_path.exists());
    // 重复 stop（Drop 还会再调用一次）必须是安全的。
    server.stop();
}

#[test]
fn socket_directory_is_created_private() {
    // socket 放在只有属主能进入的目录里，macOS / BSD 的 socket 文件权限位不可靠，
    // 目录权限才是「同机其它用户无法连接」的依据。
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let dir = temp_dir.path().join("gitguard-ipc");
    let socket_path = dir.join("gitguard.sock");
    let server = IpcServer::start(
        socket_path.clone(),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect("the IPC server should start");

    let mode = std::fs::metadata(&dir)
        .expect("the socket directory should have metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, SOCKET_DIR_MODE, "socket 目录必须只有属主可进入");

    drop(server);
}

#[test]
fn an_existing_loose_socket_directory_is_tightened() {
    // 升级前按默认 umask 创建出来的目录是 0755；启动时应收紧到 0700。
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let dir = temp_dir.path().join("gitguard-ipc");
    std::fs::create_dir(&dir).expect("create socket directory");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))
        .expect("loosen the socket directory");

    let server = IpcServer::start(
        dir.join("gitguard.sock"),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect("the IPC server should start");

    let mode = std::fs::metadata(&dir)
        .expect("the socket directory should have metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, SOCKET_DIR_MODE);

    drop(server);
}

#[test]
fn a_second_server_on_the_same_path_is_rejected_without_disturbing_the_first() {
    // 回归：旧实现会无条件删除路径上的 socket，第二个实例启动就把第一个实例
    // 仍在使用的 socket 删掉，Hook 于是连到一个没人监听的路径。
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let first = IpcServer::start(
        socket_path.clone(),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect("the first IPC server should start");

    let error = IpcServer::start(
        socket_path.clone(),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect_err("a live socket must not be replaced");
    let text = error.to_string();
    assert!(matches!(error, GitGuardError::Io(_)), "{error:?}");
    assert!(text.contains("already listening"), "{text}");
    assert!(socket_path.exists(), "第一个实例的 socket 不得被删除");

    // 关键断言：第一个实例不受影响，仍然能正常服务。
    let response =
        send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(5))
            .expect("the first server should still answer");
    assert_eq!(response.decision, ConfirmationDecision::Confirmed);

    drop(first);
    assert!(!socket_path.exists());
}

#[test]
fn a_stale_socket_file_is_replaced() {
    // 上次进程异常退出留下的 socket 文件连不上，属于残留，应被替换掉。
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    {
        let stale = UnixListener::bind(&socket_path).expect("bind a stale listener");
        drop(stale);
    }
    assert!(socket_path.exists(), "测试前提：残留 socket 文件存在");

    let server = IpcServer::start(
        socket_path.clone(),
        Arc::new(ConfirmingHandler::new(Duration::ZERO)),
    )
    .expect("a stale socket file should be replaced");

    let response =
        send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(5))
            .expect("the restarted server should answer");
    assert_eq!(response.decision, ConfirmationDecision::Confirmed);

    drop(server);
}

#[test]
fn server_survives_malformed_json_and_keeps_serving() {
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let handler = Arc::new(ConfirmingHandler::new(Duration::ZERO));
    let calls = Arc::clone(&handler.calls);
    let server =
        IpcServer::start(socket_path.clone(), handler).expect("the IPC server should start");

    {
        let mut stream = UnixStream::connect(&socket_path).expect("the test client should connect");
        stream
            .write_all(b"this is not a json request\n")
            .expect("the malformed request should be written");
        // 服务端不会回包，只会关闭连接；读到空串或超时都说明它没有崩溃。
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let mut response_line = String::new();
        let _ = BufReader::new(&stream).read_line(&mut response_line);
    }

    // 关键断言：处理过非法输入后，服务端仍然能正常响应下一次请求。
    let response =
        send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(5))
            .expect("the server should keep serving after malformed input");
    assert_eq!(response.decision, ConfirmationDecision::Confirmed);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    drop(server);
}

#[test]
fn server_keeps_serving_after_a_handler_panic() {
    // 回归：handler panic 只让连接线程悄悄退出，桌面端不留任何痕迹。
    // 现在 panic 会被拦下并记一行日志，服务本身必须继续工作。
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let handler = Arc::new(PanickingOnceHandler {
        calls: Arc::new(AtomicUsize::new(0)),
    });
    let calls = Arc::clone(&handler.calls);
    let server =
        IpcServer::start(socket_path.clone(), handler).expect("the IPC server should start");

    // 第一次请求会让 handler panic：连接被关闭，客户端拿到 IPC 错误，
    // 绝不能把「没有响应」当成确认。
    let error = send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(5))
        .expect_err("a panicking handler must surface as an IPC error");
    assert!(matches!(error, GitGuardError::IpcError(_)));

    // 关键断言：服务仍在监听，下一次请求能正常拿到响应。
    let response =
        send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(5))
            .expect("the server should keep serving after a handler panic");
    assert_eq!(response.decision, ConfirmationDecision::Cancelled);
    assert_eq!(calls.load(Ordering::Relaxed), 2);

    drop(server);
}
