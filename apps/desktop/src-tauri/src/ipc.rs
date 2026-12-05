//! IPC 服务端：接收 Hook 的确认请求、等待用户决定并按截止时间回包。
//!
//! 等待预算要早于 CLI 的读超时结束，否则界面会显示「已确认」而 Hook 已放弃。

use crate::prelude::*;
use crate::state::confirmation::PendingPush;
use crate::state::{lock, now_epoch_secs, AppState};

/// 桌面端比 CLI 更早结束等待的余量。
///
/// CLI 的 socket 读超时在「发出请求之前」就开始计时，桌面端从「收到请求时」才开始，
/// 两者相差一次连接与写入。留出这段余量后，桌面端就不会在 CLI 已经放弃之后才回
/// `Confirmed`——否则界面显示「已确认」，实际推送已被 Hook 拒绝。
pub(crate) const CONFIRMATION_DEADLINE_MARGIN: Duration = Duration::from_millis(250);

/// 桌面端等待时长的下限，避免极短超时被余量削成 0。
pub(crate) const MIN_CONFIRMATION_WAIT: Duration = Duration::from_millis(500);

/// IPC 处理器实现：桌面端就是 Hook 的确认服务端。
impl IpcHandler for AppState {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        let request_id = request.request_id.clone();
        let error_response =
            |decision: ConfirmationDecision, message: &str| PushConfirmationResponse {
                request_id: request_id.clone(),
                decision,
                message: message.to_string(),
            };

        // 截止时间从「入口时刻」起算：`build_view` 要逐 ref 起 Git 子进程（耗时不设限），
        // 若等预览构建完再起算，CLI 已经放弃等待时界面还会回「已确认」，谎报成功。
        let received_at = SystemTime::now();
        let received_at_epoch_secs = now_epoch_secs();
        let timeout_seconds = self.timeout_seconds();
        let deadline = received_at + confirmation_wait_budget(timeout_seconds);

        // 列不出提交就无法让用户判断「要推什么」，此时只能拒绝。
        // 视图里的倒计时按同一份预算扣掉已经消耗的构建时间；扣成 0 时前端显示
        // 已过期并禁用确认按钮，后端随后也按超时拒绝，两边都不会谎报还能确认。
        let view = match self.build_view(
            &request,
            remaining_timeout_seconds(deadline, SystemTime::now()),
            received_at_epoch_secs,
        ) {
            Ok(view) => view,
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not preview the push request {request_id}: {error}"
                ));
                return error_response(ConfirmationDecision::Error, "commit list unavailable");
            }
        };

        let (decision_tx, decision_rx) = mpsc::channel();
        {
            let mut pending = lock(&self.pending);
            if let Some(previous) = pending.replace(PendingPush {
                request,
                view: view.clone(),
                decision_tx,
                deadline,
            }) {
                // 同一时间只处理一个请求：新请求到来时，旧请求按取消处理。
                let _ = previous.decision_tx.send(ConfirmationDecision::Cancelled);
            }
        }
        self.notify_frontend(&view);

        match decision_rx.recv_timeout(remaining_until(deadline, SystemTime::now())) {
            Ok(decision) => PushConfirmationResponse {
                request_id,
                decision,
                message: String::new(),
            },
            Err(RecvTimeoutError::Timeout) => {
                self.clear_pending(&request_id);
                error_response(ConfirmationDecision::Timeout, "confirmation timed out")
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.clear_pending(&request_id);
                error_response(ConfirmationDecision::Error, "no decision was produced")
            }
        }
    }
}

/// 桌面端等待用户决定的时长：比配置值少一段余量，保证回执能在 CLI 放弃前送出。
pub(crate) fn confirmation_wait_budget(timeout_seconds: u64) -> Duration {
    Duration::from_secs(timeout_seconds)
        .saturating_sub(CONFIRMATION_DEADLINE_MARGIN)
        .max(MIN_CONFIRMATION_WAIT)
}

/// 从入口时刻算出的确认预算里扣掉已经消耗的时间。
///
/// 向下取整：展示出来的剩余时间永远不会多于真实可用时间（宁可早一点显示已过期），
/// 扣成 0 时不 panic，前端把请求显示成已过期并禁用确认按钮。
pub(crate) fn remaining_timeout_seconds(deadline: SystemTime, now: SystemTime) -> u64 {
    remaining_until(deadline, now).as_secs()
}

/// 距截止时间还剩多久；墙钟回拨或已经过期时返回 0（按超时处理，fail-closed）。
pub(crate) fn remaining_until(deadline: SystemTime, now: SystemTime) -> Duration {
    deadline.duration_since(now).unwrap_or(Duration::ZERO)
}

/// 启动 IPC 服务；失败时记录稳定错误码，界面会提示「桌面端未被 Hook 使用」。
pub(crate) fn start_ipc_server(state: &Arc<AppState>) -> Option<IpcServer> {
    let socket_path = match gitguard_ipc::default_socket_path() {
        Ok(path) => path,
        Err(error) => {
            warn_line(&format!(
                "gitguard: could not resolve the IPC socket path: {error}"
            ));
            return None;
        }
    };

    match IpcServer::start(socket_path, Arc::clone(state)) {
        Ok(server) => Some(server),
        Err(error) => {
            warn_line(&format!(
                "gitguard: could not start the IPC server: {error}"
            ));
            None
        }
    }
}
