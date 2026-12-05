//! 待确认请求的生命周期：登记、取用即消费、确认/取消、截止时间与提交预览。
//!
//! 安全关键：确认时先校验「手输 yes」，再核对截止时间，最后重新校验 ref 未变化，
//! 三者全过才回 `Confirmed`；任何一步不满足都按失败处理，绝不放行。

use super::*;

/// 通知前端「有新的待确认请求」的 Tauri 事件名。
const EVENT_PUSH_REQUEST_RECEIVED: &str = "push-request-received";

/// 主窗口标签，与 `tauri.conf.json` 中的 `app.windows[0].label` 一致。
const MAIN_WINDOW_LABEL: &str = "main";

/// 等待用户决定的推送请求；确认/取消时通过 `decision_tx` 唤醒 IPC 线程。
pub(crate) struct PendingPush {
    pub(crate) request: PushConfirmationRequest,
    pub(crate) view: PushConfirmationView,
    pub(crate) decision_tx: mpsc::Sender<ConfirmationDecision>,
    /// 桌面端自己的确认截止时间，早于 CLI 的等待上限。
    ///
    /// 用墙钟（`SystemTime`）而不是单调时钟：后者在系统休眠期间不前进，
    /// 会让待确认请求在唤醒后仍保留原来的剩余时间。
    pub(crate) deadline: SystemTime,
}

impl AppState {
    /// 取出与 `request_id` 匹配的待确认请求；ID 不匹配时保留现有请求。
    pub(crate) fn take_pending(&self, request_id: &str) -> Option<PendingPush> {
        let mut pending = lock(&self.pending);
        match pending.as_ref() {
            Some(current) if current.view.request_id == request_id => pending.take(),
            _ => None,
        }
    }

    /// 超时后清理待确认请求；只清理同一条，避免误删更新的请求。
    pub(crate) fn clear_pending(&self, request_id: &str) {
        let mut pending = lock(&self.pending);
        if pending
            .as_ref()
            .is_some_and(|current| current.view.request_id == request_id)
        {
            pending.take();
        }
    }

    /// 用户确认：重新校验 ref 后告诉 Hook「已确认」。
    ///
    /// 真正执行推送的是原始 `git push`，本进程不执行任何 Git 命令。
    /// 确认文本与终端通道同一口径（`trim` 后必须是 `yes`）：前端按钮只是交互提示，
    /// 直接调用命令的 JS 也必须提供正确文本才能走到 ref 校验。
    /// 校验失败时先告诉 Hook「出错」，Hook 因此会拒绝本次 push；
    /// 校验通过才发出 `Confirmed`，Hook 以退出码 0 放行。
    pub(crate) fn confirm_push(
        &self,
        request_id: &str,
        confirmation_text: &str,
    ) -> std::result::Result<(), ConfirmationError> {
        if !confirmation_text_is_yes(confirmation_text) {
            return Err(ConfirmationError::InvalidText);
        }

        let pending = self
            .take_pending(request_id)
            .ok_or(ConfirmationError::NoPendingRequest)?;

        // 已经到了桌面端自己的截止时间：CLI 多半已在它的超时边界放弃等待，
        // 此时再回「已确认」只会让界面谎报成功，因此按超时处理。
        if SystemTime::now() >= pending.deadline {
            let _ = pending.decision_tx.send(ConfirmationDecision::Timeout);
            return Err(ConfirmationError::NoPendingRequest);
        }

        let repo = Path::new(&pending.request.repository_path);
        if let Err(error) =
            gitguard_git::verify_push_preconditions(repo, &pending.request.ref_updates)
        {
            let _ = pending.decision_tx.send(ConfirmationDecision::Error);
            return Err(ConfirmationError::RefChanged(error));
        }

        // Hook 已超时离开时不能再回「已确认」，否则界面显示成功但用户什么都没推。
        if pending
            .decision_tx
            .send(ConfirmationDecision::Confirmed)
            .is_err()
        {
            return Err(ConfirmationError::NoPendingRequest);
        }

        Ok(())
    }

    /// 用户取消：唤醒 Hook 并让它拒绝 push。
    pub(crate) fn cancel_push(&self, request_id: &str) -> bool {
        match self.take_pending(request_id) {
            Some(pending) => {
                let _ = pending.decision_tx.send(ConfirmationDecision::Cancelled);
                true
            }
            None => false,
        }
    }

    /// 通知前端有新的待确认请求，并把窗口带到前台。
    ///
    /// 图形客户端（SourceTree、VS Code）里执行 push 时用户正盯着客户端，
    /// 确认窗口若在后台，很容易一直等到超时。窗口操作只是提醒手段，
    /// 失败不影响安全判断，因此统一忽略错误。app handle 尚未就绪时跳过（前端也会主动查询）。
    pub(crate) fn notify_frontend(&self, view: &PushConfirmationView) {
        let handle = lock(&self.app_handle).clone();
        let Some(handle) = handle else {
            return;
        };
        // 事件只是「刷新提示」，发送失败不影响安全判断。
        let _ = handle.emit(EVENT_PUSH_REQUEST_RECEIVED, view);

        if let Some(window) = handle.get_webview_window(MAIN_WINDOW_LABEL) {
            let _ = window.show();
            let _ = window.set_focus();
            // 窗口已被其它应用遮住时，再请求一次系统级的注意力提示。
            let _ = window.request_user_attention(Some(UserAttentionType::Critical));
        }
    }

    /// 把 Hook 请求整理成展示数据（含每个 ref 的提交列表）。
    ///
    /// 列不出提交就无法让用户判断「要推什么」，因此任何一步失败都返回错误，
    /// 由调用方直接拒绝，而不是让用户盲签。
    ///
    /// 界面上的文字来自 Hook argv 与仓库内容：`remote_url` 先脱敏，
    /// `remote_name` 与提交元数据先过滤控制字符/bidi（与终端通道同一套规则），
    /// 用户才是对着可信的文案决定要不要手输 yes。`timeout_seconds` 与
    /// `received_at_epoch_secs` 由调用方按入口时刻算好传入（见 `handle_push_request`）。
    pub(crate) fn build_view(
        &self,
        request: &PushConfirmationRequest,
        timeout_seconds: u64,
        received_at_epoch_secs: u64,
    ) -> Result<PushConfirmationView> {
        let repo = Path::new(&request.repository_path);
        let mut refs = Vec::with_capacity(request.ref_updates.len());

        for update in &request.ref_updates {
            let kind = if update.is_deletion() {
                "delete"
            } else if update.is_creation() {
                "create"
            } else if gitguard_git::rewrites_remote_history(repo, update) {
                // 非快进更新会丢弃远端提交；无法判断时也归入此类，宁可多提示。
                "rewrite"
            } else {
                "update"
            };
            // 删除远端 ref 时本地没有对象，不需要（也无法）列提交。
            let commits = if update.is_deletion() {
                Vec::new()
            } else {
                // 用请求里的 remote 名排除目标远端已有的提交，避免预览范围与实际不符。
                gitguard_git::list_commits(
                    repo,
                    &request.remote_name,
                    &update.remote_oid,
                    &update.local_oid,
                )?
                .into_iter()
                .map(sanitize_commit)
                .collect()
            };
            refs.push(RefPreviewView {
                local_ref: update.local_ref.clone(),
                remote_ref: update.remote_ref.clone(),
                kind,
                commits,
            });
        }

        Ok(PushConfirmationView {
            request_id: request.request_id.clone(),
            repository_path: request.repository_path.clone(),
            remote_name: gitguard_audit::sanitize_text(&request.remote_name),
            // 该字段只用于展示；判定与审计仍使用 IPC 传来的原始 URL。
            remote_url: gitguard_audit::redact_url(&request.remote_url),
            refs,
            timeout_seconds,
            received_at_epoch_secs,
        })
    }
}
