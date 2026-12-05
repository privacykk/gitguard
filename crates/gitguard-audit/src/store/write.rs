//! 审计文件的打开与原子写：`0600` 权限、临时文件 + rename、权限收紧。
//!
//! 这里只负责把字节安全地落到磁盘，不判断是否放行，也不解析内容。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

use gitguard_core::{GitGuardError, Result};

use super::AUDIT_FILE_NAME;

/// 打开（必要时创建）权限为 `0600` 的追加文件。
pub(super) fn open_private_append(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|error| {
        GitGuardError::Io(format!(
            "could not open the audit log {}: {error}",
            path.display()
        ))
    })?;
    restrict_permissions(path)?;
    Ok(file)
}

/// 原子替换文件：同目录临时文件写完并刷盘后再 rename。
pub(super) fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or_else(|| {
        GitGuardError::Internal(format!(
            "audit path {} has no parent directory",
            path.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|error| {
        GitGuardError::Io(format!(
            "could not create the audit directory {}: {error}",
            parent.display()
        ))
    })?;

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(AUDIT_FILE_NAME);
    let temp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));

    if let Err(error) = write_private(&temp_path, bytes, false) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(GitGuardError::Io(format!(
            "could not replace the audit log {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

/// 新建一个权限为 `0600` 的文件；目标已存在时失败，不覆盖用户文件。
pub(crate) fn write_new_private(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            GitGuardError::Io(format!(
                "could not create the directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    write_private(path, bytes, true)
}

/// 写出完整内容并刷盘；`create_new` 为真时拒绝覆盖已有文件。
fn write_private(path: &Path, bytes: &[u8], create_new: bool) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(path).map_err(|error| {
        GitGuardError::Io(format!("could not create {}: {error}", path.display()))
    })?;
    restrict_permissions(path)?;
    file.write_all(bytes).map_err(|error| {
        GitGuardError::Io(format!("could not write {}: {error}", path.display()))
    })?;
    file.sync_all()
        .map_err(|error| GitGuardError::Io(format!("could not flush {}: {error}", path.display())))
}

/// 把文件权限收紧到 `0600`（仅 Unix）；其它平台由系统默认权限决定。
#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|error| {
        GitGuardError::Io(format!(
            "could not restrict the permissions of {}: {error}",
            path.display()
        ))
    })
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<()> {
    Ok(())
}
