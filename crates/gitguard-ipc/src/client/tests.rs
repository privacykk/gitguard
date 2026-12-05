use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use gitguard_core::{ConfirmationDecision, GitGuardError};

use crate::test_support::{sample_request, temp_socket_path, ConfirmingHandler};
use crate::IpcServer;

use super::*;

#[test]
fn client_receives_the_handler_response() {
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let handler = Arc::new(ConfirmingHandler::new(Duration::ZERO));
    let calls = Arc::clone(&handler.calls);
    let server =
        IpcServer::start(socket_path.clone(), handler).expect("the IPC server should start");

    let request = sample_request();
    let response = send_confirmation_request(&socket_path, &request, Duration::from_secs(5))
        .expect("the round trip should succeed");

    assert_eq!(response.request_id, request.request_id);
    assert_eq!(response.decision, ConfirmationDecision::Confirmed);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    drop(server);
}

#[test]
fn client_reports_an_ipc_error_when_no_server_is_listening() {
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);

    let error = send_confirmation_request(&socket_path, &sample_request(), Duration::from_secs(1))
        .expect_err("connecting without a server must fail");

    assert!(matches!(error, GitGuardError::IpcError(_)));
}

#[test]
fn client_reports_an_ipc_error_when_the_response_times_out() {
    let temp_dir = tempfile::tempdir().expect("a temporary directory should be created");
    let socket_path = temp_socket_path(&temp_dir);
    let handler = Arc::new(ConfirmingHandler::new(Duration::from_millis(500)));
    let server =
        IpcServer::start(socket_path.clone(), handler).expect("the IPC server should start");

    let error =
        send_confirmation_request(&socket_path, &sample_request(), Duration::from_millis(100))
            .expect_err("a slow handler must surface as an IPC error, never as approval");

    assert!(matches!(error, GitGuardError::IpcError(_)));

    drop(server);
}
