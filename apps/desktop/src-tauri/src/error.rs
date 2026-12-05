//! 稳定错误码与命令层错误类型。
//!
//! 命令层只向前端返回这里的码，不返回面向用户的句子；文案由前端语言包负责。

use crate::prelude::*;

/// 前端可翻译的稳定错误码。命令只返回这些码，不返回面向用户的句子。
pub(crate) const ERROR_CONFIGURATION_UNREADABLE: &str = "configuration_unreadable";
pub(crate) const ERROR_CONFIGURATION_WRITE_FAILED: &str = "configuration_write_failed";
pub(crate) const ERROR_REPOSITORY_NOT_FOUND: &str = "repository_not_found";
pub(crate) const ERROR_HOOK_INSTALL_FAILED: &str = "hook_install_failed";
/// 卸载 Hook 失败（例如 Hook 已被其它工具替换）：配置记录必须保留，由用户先处理。
pub(crate) const ERROR_HOOK_UNINSTALL_FAILED: &str = "hook_uninstall_failed";
pub(crate) const ERROR_CLI_NOT_FOUND: &str = "cli_binary_not_found";
pub(crate) const ERROR_NOT_A_REPOSITORY: &str = "not_a_repository";
/// 用户填写的路径不是绝对路径：相对路径会按桌面端进程的当前目录解析，结果不可预期。
pub(crate) const ERROR_PATH_NOT_ABSOLUTE: &str = "path_not_absolute";
pub(crate) const ERROR_NO_PENDING_REQUEST: &str = "no_pending_request";
pub(crate) const ERROR_REQUEST_INVALID: &str = "request_invalid";
pub(crate) const ERROR_INVALID_TIMEOUT: &str = "invalid_timeout";
pub(crate) const ERROR_IPC_UNAVAILABLE: &str = "ipc_unavailable";
pub(crate) const ERROR_INTERNAL: &str = "internal_error";
/// 审计文件存在但无法读取（权限、路径被占用等）；界面据此提示「审计暂不可用」。
pub(crate) const ERROR_AUDIT_UNREADABLE: &str = "audit_unreadable";
/// 诊断摘要写盘失败。
pub(crate) const ERROR_DIAGNOSTICS_WRITE_FAILED: &str = "diagnostics_write_failed";
/// 提交身份字段不合法（名称/邮箱形状不对）。
pub(crate) const ERROR_IDENTITY_INVALID: &str = "identity_invalid";
/// 要引用或删除的身份 id 在配置里不存在。
pub(crate) const ERROR_IDENTITY_NOT_FOUND: &str = "identity_not_found";
/// 身份仍被仓库显式绑定（或它是默认身份）且没有给出接替它的身份。
pub(crate) const ERROR_IDENTITY_IN_USE: &str = "identity_in_use";

/// 没有可应用的身份（未绑定、绑定失效或 Git 配置读不到）。
pub(crate) const ERROR_IDENTITY_APPLY_UNAVAILABLE: &str = "identity_apply_unavailable";

/// 写入仓库本地 Git 配置失败（已尝试回滚）。
pub(crate) const ERROR_IDENTITY_APPLY_FAILED: &str = "identity_apply_failed";

/// 写入后回读不一致（已回滚，按失败处理）。
pub(crate) const ERROR_IDENTITY_APPLY_VERIFICATION_FAILED: &str =
    "identity_apply_verification_failed";
/// 分支规则不合法（模式含禁止字符、决策不是稳定取值）。
pub(crate) const ERROR_BRANCH_RULE_INVALID: &str = "branch_rule_invalid";
/// 读取仓库 remote 失败，无法刷新快照。
pub(crate) const ERROR_REMOTE_SYNC_FAILED: &str = "remote_sync_failed";

/// 命令失败时返回给前端的结构：只有一个稳定错误码。
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct CommandError {
    pub(crate) code: &'static str,
}

pub(crate) fn command_error(code: &'static str) -> CommandError {
    CommandError { code }
}

/// 用户确认失败的原因，供命令层映射成稳定错误码。
#[derive(Debug)]
pub(crate) enum ConfirmationError {
    /// 请求已超时、已取消，或根本不存在。
    NoPendingRequest,
    /// 用户没有输入确认文本（`trim` 后不等于 `yes`）。
    InvalidText,
    /// 确认后 ref 已经变化，不能再放行。
    RefChanged(GitGuardError),
}

/// 只用于写 stderr 日志；程序行为不依赖这段文本。
impl std::fmt::Display for ConfirmationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPendingRequest => {
                write!(formatter, "the confirmation request is no longer pending")
            }
            Self::InvalidText => write!(formatter, "the confirmation text is not yes"),
            Self::RefChanged(error) => write!(formatter, "refs changed before the push: {error}"),
        }
    }
}

/// 确认失败的稳定错误码；命令层只往上传码。
pub(crate) fn confirmation_error_code(error: ConfirmationError) -> &'static str {
    match error {
        ConfirmationError::NoPendingRequest => ERROR_NO_PENDING_REQUEST,
        // 文本不对与 ref 变化都归入「请求已不可确认」，前端已有对应文案。
        ConfirmationError::InvalidText | ConfirmationError::RefChanged(_) => ERROR_REQUEST_INVALID,
    }
}

/// 「手输 yes」的 Rust 侧校验：与终端通道一致，`trim` 后必须精确等于小写 `yes`。
///
/// 前端的按钮可用性与本函数是两层校验：界面状态不构成安全控制，
/// 只有这里通过才可能给 Hook 回 `Confirmed`。
pub(crate) fn confirmation_text_is_yes(text: &str) -> bool {
    text.trim() == "yes"
}
