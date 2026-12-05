//! 各模块测试共用的处理器与请求构造；只在测试构建里编译。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gitguard_core::{
    ConfirmationDecision, PushConfirmationRequest, PushConfirmationResponse, RefUpdate,
};

use crate::server::IpcHandler;

/// 测试用处理器：记录被调用的次数，并按需模拟「用户思考很久」。
pub(crate) struct ConfirmingHandler {
    pub(crate) calls: Arc<AtomicUsize>,
    pub(crate) delay: Duration,
}

impl ConfirmingHandler {
    pub(crate) fn new(delay: Duration) -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            delay,
        }
    }
}

impl IpcHandler for ConfirmingHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Confirmed,
            message: "approved in test".to_string(),
        }
    }
}

pub(crate) fn sample_request() -> PushConfirmationRequest {
    PushConfirmationRequest {
        request_id: "6f1c5d2e-4b8a-4c62-9dc0-1d2f3a4b5c6d".to_string(),
        repository_path: "/tmp/example-repository".to_string(),
        remote_name: "origin".to_string(),
        remote_url: "git@example.com:team/project.git".to_string(),
        ref_updates: vec![RefUpdate {
            local_ref: "refs/heads/main".to_string(),
            local_oid: "a".repeat(40),
            remote_ref: "refs/heads/main".to_string(),
            remote_oid: "b".repeat(40),
        }],
        timestamp_epoch_secs: 1_760_000_000,
    }
}

pub(crate) fn temp_socket_path(temp_dir: &tempfile::TempDir) -> PathBuf {
    temp_dir.path().join("gitguard.sock")
}

/// 第一次调用就 panic、之后正常响应的处理器。
pub(crate) struct PanickingOnceHandler {
    pub(crate) calls: Arc<AtomicUsize>,
}

impl IpcHandler for PanickingOnceHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
            panic!("handler exploded while confirming");
        }
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Cancelled,
            message: "second call answered normally".to_string(),
        }
    }
}
