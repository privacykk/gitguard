//! Hook 的安装与卸载：备份用户原有 Hook、原子写入脚本、失败回滚。

use std::fs;
use std::path::Path;

use gitguard_core::{GitGuardError, Result};

use crate::health::{is_verifiable_gitguard_hook, read_existing_hook};
use crate::paths::{hook_paths, HOOK_FILE_NAME};
use crate::script::{build_script, shell_quote, validate_repository_id};

/// 安装 GitGuard 的 `pre-push` Hook。
///
/// `repository_id` 是这条仓库记录在配置里的 id，会写进脚本传给 CLI，
/// 让 CLI 在「配置记录丢失」时仍能判断出这是一条已登记的 Hook。
///
/// 行为：
/// - Hook 不存在：直接写入 GitGuard 脚本；
/// - Hook 是可校验的 GitGuard 脚本（整行标记 + 合法调用行）：按当前二进制路径与 id
///   重写，不会重复备份；
/// - Hook 是用户的其它脚本（包括只保留了标记、调用行已被删改的脚本）：先备份为
///   `pre-push.gitguard-backup`，再写入链式调用脚本，绝不覆盖；
/// - Hook 是别人的脚本、但备份已存在：说明有人绕过 GitGuard 改了 Hook，
///   此时拒绝继续，避免把用户原有的 Hook 覆盖掉。
///
/// 备份建立之后的任何失败都会删掉这次新建的备份：否则会留下「用户 Hook 原样 +
/// 备份已存在」的死锁状态，下一次安装会被误判成「Hook 被外部修改」，卸载也会拒绝。
///
/// 写入采用「同目录临时文件 + rename」，避免中途失败留下半截脚本。
pub fn install_hook(repo_path: &Path, gitguard_binary: &Path, repository_id: &str) -> Result<()> {
    validate_repository_id(repository_id)?;

    let binary = shell_quote(gitguard_binary)?;
    let paths = hook_paths(repo_path)?;

    fs::create_dir_all(&paths.hooks_dir).map_err(|error| {
        GitGuardError::Io(format!(
            "could not create the hook directory {}: {error}",
            paths.hooks_dir.display()
        ))
    })?;

    let existing = read_existing_hook(&paths.hook)?;
    let backup_exists = paths.backup.exists();

    // 本次调用是否新建了备份：后续步骤失败时要删掉它，避免留下孤儿备份。
    let mut created_backup = false;

    let script = match existing {
        Some(content) if is_verifiable_gitguard_hook(&content) => {
            // 已由 GitGuard 管理：沿用是否备份过的事实，只刷新脚本内容。
            build_script(
                &binary,
                repository_id,
                backup_exists.then_some(paths.backup.as_path()),
            )
        }
        Some(_) => {
            if backup_exists {
                return Err(GitGuardError::InvalidInput(format!(
                    "refusing to install: {} was modified outside GitGuard and {} already exists",
                    paths.hook.display(),
                    paths.backup.display()
                )));
            }
            // 从这一刻起备份可能已经落盘，任何失败都要清理。
            created_backup = true;
            if let Err(error) = backup_existing_hook(&paths.hook, &paths.backup) {
                discard_backup(&paths.backup, created_backup);
                return Err(error);
            }
            build_script(&binary, repository_id, Some(&paths.backup))
        }
        None => build_script(
            &binary,
            repository_id,
            backup_exists.then_some(paths.backup.as_path()),
        ),
    };

    let script = match script {
        Ok(script) => script,
        Err(error) => {
            discard_backup(&paths.backup, created_backup);
            return Err(error);
        }
    };

    if let Err(error) = write_hook(&paths.hook, &script) {
        discard_backup(&paths.backup, created_backup);
        return Err(error);
    }

    Ok(())
}

/// 卸载 GitGuard 的 `pre-push` Hook。
///
/// - 备份存在：把备份还原成 `pre-push`，用户原本的 Hook 继续生效；
/// - 没有备份：删除 GitGuard 写入的 Hook 文件；
/// - Hook 已不是可校验的 GitGuard 脚本（被其它工具替换，或保留标记却删改了调用行）：
///   不做任何删除，返回错误；
/// - Hook 与备份都不存在：视为已经卸载，直接成功。
pub fn uninstall_hook(repo_path: &Path) -> Result<()> {
    let paths = hook_paths(repo_path)?;
    let existing = read_existing_hook(&paths.hook)?;
    let backup_exists = paths.backup.exists();

    match existing {
        None => {
            // 只有备份时说明人工删掉了 Hook，仍然把用户的 Hook 放回去。
            if backup_exists {
                restore_backup(&paths.backup, &paths.hook)?;
            }
            Ok(())
        }
        Some(content) if is_verifiable_gitguard_hook(&content) => {
            if backup_exists {
                fs::remove_file(&paths.hook).map_err(|error| {
                    GitGuardError::Io(format!(
                        "could not remove the GitGuard hook {}: {error}",
                        paths.hook.display()
                    ))
                })?;
                restore_backup(&paths.backup, &paths.hook)
            } else {
                fs::remove_file(&paths.hook).map_err(|error| {
                    GitGuardError::Io(format!(
                        "could not remove the GitGuard hook {}: {error}",
                        paths.hook.display()
                    ))
                })
            }
        }
        Some(_) => Err(GitGuardError::InvalidInput(format!(
            "refusing to uninstall: {} was not installed by GitGuard",
            paths.hook.display()
        ))),
    }
}

/// 把现有 Hook 备份成 `<hook>.gitguard-backup`，并确保备份可执行。
fn backup_existing_hook(hook: &Path, backup: &Path) -> Result<()> {
    // `fs::copy` 会保留权限位，后面的补执行位只增不改，尽量贴近用户原本的权限。
    fs::copy(hook, backup).map_err(|error| {
        GitGuardError::Io(format!(
            "could not back up the existing hook {}: {error}",
            hook.display()
        ))
    })?;
    // 备份会被链式脚本直接执行，必须是可执行文件；某些工具写出的 Hook 会丢掉执行位。
    add_executable_bit(backup)
}

/// 回滚本次调用新建的备份；既有备份（`created` 为 false）一律不动。
fn discard_backup(backup: &Path, created: bool) {
    if created {
        // 清理失败也不能覆盖原始错误：用户拿到的第一手原因更重要。
        let _ = fs::remove_file(backup);
    }
}

/// 把脚本原子地写到 Hook 路径，并赋予可执行权限。
///
/// 补执行位放在 rename 之前：rename 是最后一步，失败时目标 Hook 完全没被动过，
/// 调用方可以安全地回滚刚建立的备份（否则会出现「Hook 已被替换、备份已删除」）。
fn write_hook(hook: &Path, script: &str) -> Result<()> {
    let dir = hook.parent().ok_or_else(|| {
        GitGuardError::Internal(format!(
            "hook path {} has no parent directory",
            hook.display()
        ))
    })?;

    // 临时文件与目标同目录，rename 才能一次替换；名字带后缀，不会被 Git 当成 Hook。
    let temp_path = dir.join(format!("{HOOK_FILE_NAME}.gitguard-tmp"));

    if let Err(error) = write_file(&temp_path, script) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = set_executable(&temp_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = fs::rename(&temp_path, hook) {
        let _ = fs::remove_file(&temp_path);
        return Err(GitGuardError::Io(format!(
            "could not replace the hook {}: {error}",
            hook.display()
        )));
    }

    Ok(())
}

/// 写文件并刷盘；失败时清理由调用方负责。
fn write_file(path: &Path, contents: &str) -> Result<()> {
    use std::io::Write;

    let mut file = fs::File::create(path).map_err(|error| {
        GitGuardError::Io(format!("could not create {}: {error}", path.display()))
    })?;
    file.write_all(contents.as_bytes()).map_err(|error| {
        GitGuardError::Io(format!("could not write {}: {error}", path.display()))
    })?;
    file.sync_all()
        .map_err(|error| GitGuardError::Io(format!("could not flush {}: {error}", path.display())))
}

/// 给 Hook 加上可执行权限；Git 只有在 Hook 可执行时才会调用它。
#[cfg(unix)]
fn set_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|error| {
        GitGuardError::Io(format!(
            "could not make the hook {} executable: {error}",
            path.display()
        ))
    })
}

/// 非 Unix 平台没有 POSIX 权限位，交给 Git for Windows 自行判断。
#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<()> {
    Ok(())
}

/// 给备份补「属主可执行」位，同时保留其余权限位。
///
/// 备份之后会被还原成用户的 Hook，所以不能像自己的脚本那样直接写成 0755：
/// 用户原本 0700 的 Hook 卸载后必须还是 0700，而不是被静默放宽成人人可读可执行。
#[cfg(unix)]
fn add_executable_bit(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path).map_err(|error| {
        GitGuardError::Io(format!(
            "could not read the permissions of {}: {error}",
            path.display()
        ))
    })?;
    let mode = metadata.permissions().mode() & 0o7777;
    if mode & 0o111 != 0 {
        return Ok(());
    }

    fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o100)).map_err(|error| {
        GitGuardError::Io(format!(
            "could not make the backup hook {} executable: {error}",
            path.display()
        ))
    })
}

/// 非 Unix 平台没有 POSIX 权限位，执行位由 Git for Windows 自行判断。
#[cfg(not(unix))]
fn add_executable_bit(_path: &Path) -> Result<()> {
    Ok(())
}

/// 把备份还原成 Hook；rename 保留原文件的权限位。
fn restore_backup(backup: &Path, hook: &Path) -> Result<()> {
    fs::rename(backup, hook).map_err(|error| {
        GitGuardError::Io(format!(
            "could not restore the original hook {}: {error}",
            hook.display()
        ))
    })
}

#[cfg(test)]
mod tests;
