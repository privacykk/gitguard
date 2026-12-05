//! socket 路径计算与权限常量：桌面端与 Hook 必须算出同一个位置。

use std::path::PathBuf;

use gitguard_core::{GitGuardError, Result};

/// 应用数据目录名，与 Tauri 的 bundle identifier 保持一致，便于桌面端与 Hook 找到同一个位置。
const APP_DIR_NAME: &str = "dev.gitguard.desktop";

/// IPC 运行目录：与配置文件同在一个应用数据目录下，但单独一层，
/// 这样 socket 的 `0700` 边界只作用于自己，不必改动配置目录本身的权限。
const IPC_DIR_NAME: &str = "ipc";

/// Socket 文件名。
const SOCKET_FILE_NAME: &str = "gitguard.sock";

/// socket 所在目录的权限：只有属主可以进入。
pub(crate) const SOCKET_DIR_MODE: u32 = 0o700;

/// socket 文件自身的权限；Linux 上参与连接鉴权，其它平台只作纵深防御。
pub(crate) const SOCKET_FILE_MODE: u32 = 0o600;

/// 计算默认的 IPC socket 路径。
///
/// - macOS：`~/Library/Application Support/dev.gitguard.desktop/ipc/gitguard.sock`
/// - Linux：`~/.config/dev.gitguard.desktop/ipc/gitguard.sock`
///   （可用 `XDG_CONFIG_HOME` 覆盖；当前实现统一放在用户配置目录，便于 MVP 调试）
///
/// 启动时会把 `ipc/` 子目录收紧到 `0700`（见 [`IpcServer::start`](crate::IpcServer::start)），
/// 因此同机其它用户既进不去目录，也就连不上 socket；配置文件与审计仍在上一层目录，
/// 与 socket 的权限边界互不影响。
///
/// 如果系统无法给出配置目录（例如环境变量被清空且没有 home 目录），返回
/// [`GitGuardError::Internal`]，而不是猜一个路径——猜错会导致 Hook 与桌面端
/// 连到不同位置，Hook 因此拿不到确认，只能拒绝推送（安全但不可用）。
pub fn default_socket_path() -> Result<PathBuf> {
    let config_dir = dirs::config_dir().ok_or_else(|| {
        GitGuardError::Internal(
            "could not determine the platform config directory for the IPC socket".to_string(),
        )
    })?;
    Ok(config_dir
        .join(APP_DIR_NAME)
        .join(IPC_DIR_NAME)
        .join(SOCKET_FILE_NAME))
}

#[cfg(test)]
mod tests;
