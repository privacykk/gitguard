//! socket 文件与目录的权限收紧：真正的访问控制边界是目录的 `0700`。

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::Path;

use gitguard_core::{GitGuardError, Result};

use crate::paths::{SOCKET_DIR_MODE, SOCKET_FILE_MODE};

/// 把监听 socket 切到非阻塞模式，并把 socket 文件权限收紧为 `0600`。
///
/// 真正的访问控制是 socket 所在目录的 `0700`：macOS / BSD 不强制 socket 文件的
/// 权限位，同机其它用户只要进得了目录就能连接。这里先把文件收紧（Linux 上
/// 参与连接鉴权），再把已存在的目录收紧到 `0700`（见
/// [`tighten_socket_directory`]）。目录在 `bind` 之前就以 `0700` 创建，
/// 所以「bind → chmod」之间不存在别人可以连进来的窗口。
pub(super) fn configure_listener(listener: &UnixListener, socket_path: &Path) -> Result<()> {
    listener.set_nonblocking(true).map_err(|error| {
        GitGuardError::Io(format!(
            "failed to switch the IPC listener to non-blocking mode: {error}"
        ))
    })?;

    std::fs::set_permissions(
        socket_path,
        std::fs::Permissions::from_mode(SOCKET_FILE_MODE),
    )
    .map_err(|error| {
        GitGuardError::Io(format!(
            "failed to restrict the IPC socket permissions: {error}"
        ))
    })?;

    if let Some(parent) = socket_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        tighten_socket_directory(parent, socket_path)?;
    }

    Ok(())
}

/// 把已存在的 socket 目录收紧到 `0700`，但只对「当前用户自己的目录」生效。
///
/// 目录属主与刚创建的 socket 文件属主一致，说明这是当前用户的目录，可以安全收紧
/// （例如升级前按默认 umask 创建出来的 `0755` 目录）。不一致（例如 `/tmp`）说明
/// 是共享目录，改动会影响整台机器，因此原样保留——这种情况下 socket 仍放在共享
/// 目录里，调用方要自己承担风险。
pub(super) fn tighten_socket_directory(dir: &Path, socket_path: &Path) -> Result<()> {
    let dir_metadata = std::fs::metadata(dir).map_err(|error| {
        GitGuardError::Io(format!(
            "failed to inspect the IPC socket directory: {error}"
        ))
    })?;
    if dir_metadata.permissions().mode() & 0o077 == 0 {
        return Ok(());
    }

    let socket_metadata = std::fs::metadata(socket_path)
        .map_err(|error| GitGuardError::Io(format!("failed to inspect the IPC socket: {error}")))?;
    if dir_metadata.uid() != socket_metadata.uid() {
        return Ok(());
    }

    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(SOCKET_DIR_MODE)).map_err(
        |error| {
            GitGuardError::Io(format!(
                "failed to restrict the IPC socket directory permissions: {error}"
            ))
        },
    )
}
