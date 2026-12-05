//! 一次推送的审计记录。
//!
//! 这里只负责把事件写进 JSONL 并调用保留清理：[`reason_for_error`] 把错误类型
//! 折算成稳定原因码，同样不参与判定。

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gitguard_audit::{reason, AuditChannel, AuditEventKind, AuditResult, AuditSubject};
use gitguard_core::{GitGuardError, RefUpdate};

use crate::args::HookArgs;
use crate::outcome::report;

/// 一次推送的审计上下文。
///
/// 只负责记录，不参与任何判定：写失败只往 `stderr` 加一行提示，
/// 当前的 `Outcome` 与退出码保持不变。审计目录不可用时同样只提示一次。
pub(crate) struct AuditTrail {
    subject: AuditSubject,
    path: Option<PathBuf>,
}

impl AuditTrail {
    pub(crate) fn new(repo_key: &str, args: &HookArgs, updates: &[RefUpdate]) -> Self {
        let path = gitguard_config::config_dir()
            .ok()
            .map(|dir| gitguard_audit::audit_file_path(&dir));
        Self {
            subject: AuditSubject::new(
                repo_key,
                args.repository_id.as_deref(),
                args.remote_name.as_deref().unwrap_or_default(),
                args.remote_url.as_deref().unwrap_or_default(),
                updates.len(),
            ),
            path,
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.path.is_some()
    }

    /// 追加一条事件；写入与保留清理失败都只记录错误，不改变推送结果。
    pub(crate) fn record<W: Write>(
        &self,
        stderr: &mut W,
        event: AuditEventKind,
        result: AuditResult,
        reason_code: &str,
        request_id: Option<&str>,
        channel: AuditChannel,
    ) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let timestamp = now_epoch_secs();
        let record = self
            .subject
            .event(timestamp, event, result, reason_code, request_id, channel);
        if let Err(error) = gitguard_audit::append_event_to(path, &record) {
            report(
                stderr,
                &format!("gitguard: could not write the audit record: {error}"),
            );
            return;
        }
        if let Err(error) = gitguard_audit::enforce_retention_at(path, timestamp) {
            report(
                stderr,
                &format!("gitguard: could not apply the audit retention policy: {error}"),
            );
        }
    }
}

/// 把错误类型映射成审计原因码；只用于说明失败原因，不参与判定。
pub(crate) fn reason_for_error(error: &GitGuardError) -> &'static str {
    match error {
        GitGuardError::InvalidInput(_) => reason::INVALID_INPUT,
        GitGuardError::PolicyUnavailable(_) => reason::POLICY_UNAVAILABLE,
        GitGuardError::Io(_) => reason::IO_ERROR,
        GitGuardError::Internal(_) => reason::INTERNAL_ERROR,
        GitGuardError::IpcError(_) => reason::IPC_UNAVAILABLE,
    }
}

/// 当前 Unix 时间戳（秒）；仅用于展示请求时间，不参与任何判定。
pub(crate) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
