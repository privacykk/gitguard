//! 配置文件的路径、读取、原子写入与临时文件清理。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gitguard_core::{GitGuardError, Result};

use crate::model::AppConfig;
use crate::validation::validate_config;
use crate::SCHEMA_VERSION;

/// 配置文件名，固定放在 [`config_dir`] 目录下。
pub(crate) const CONFIG_FILE_NAME: &str = "config.json";

/// 写入用的临时文件前缀；与正式文件同目录，才能用一次 rename 完成替换。
///
/// 临时文件名必须每次都唯一（`.config.json.<pid>.<序号>.tmp`）：固定名字会让两个
/// 并发写者（例如两个桌面端实例、或同进程的两个线程）交替写同一个 inode，
/// rename 生效的可能是「前半截来自 A、后半截来自 B」的撕裂 JSON，之后 load 报错、
/// 所有推送卡在 fail-closed。
const TEMP_FILE_PREFIX: &str = ".config.json.";
const TEMP_FILE_SUFFIX: &str = ".tmp";

/// 崩溃残留的临时文件允许存活的时间：超过它就认为写者已经不在了，可以清理。
///
/// 正常一次写入是毫秒级，这个阈值只用来避免误删另一个进程正在写的临时文件。
const STALE_TEMP_FILE_AGE: Duration = Duration::from_secs(60);

/// 返回本应用的配置目录；这里只计算路径，不会创建目录。
///
/// 由 `dirs::config_dir()` 提供平台基准目录，再加上应用专属子目录，
/// 避免把配置直接散落在用户主目录里。
pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().ok_or_else(|| {
        GitGuardError::Internal("could not determine the platform configuration directory".into())
    })?;

    // macOS 的基准目录是 `~/Library/Application Support`，按 macOS 习惯用反向域名；
    // Linux / Windows 的基准目录已经是用户配置目录，直接追加应用名即可。
    let app_dir = if cfg!(target_os = "macos") {
        base.join("dev.gitguard.desktop")
    } else {
        base.join("gitguard")
    };

    Ok(app_dir)
}

/// 返回配置文件的完整路径（`<配置目录>/config.json`）。
pub fn config_file_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(CONFIG_FILE_NAME))
}

/// 从默认位置加载配置。
///
/// - 文件不存在：返回默认配置（首次运行属正常情况）；
/// - 文件内容不是合法 JSON 或版本不认识：返回 [`GitGuardError::InvalidInput`]，
///   绝不悄悄用默认值覆盖用户的文件。
pub fn load_config() -> Result<AppConfig> {
    load_config_from(&config_file_path()?)
}

/// 把配置写入默认位置。
///
/// 采用「先写同目录临时文件、再 rename 覆盖」的原子写法，
/// 避免写到一半崩溃时留下半截 JSON 把原配置破坏掉。
pub fn save_config(config: &AppConfig) -> Result<()> {
    save_config_to(config, &config_file_path()?)
}

/// 从指定文件加载配置，供默认位置、桌面端与测试共用。
pub fn load_config_from(path: &Path) -> Result<AppConfig> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        // 文件不存在说明还没保存过配置，用默认值即可，不算错误。
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(AppConfig::default()),
        Err(error) => {
            return Err(GitGuardError::Io(format!(
                "could not read config file {}: {error}",
                path.display()
            )));
        }
    };

    let config: AppConfig = serde_json::from_slice(&bytes).map_err(|error| {
        GitGuardError::InvalidInput(format!(
            "config file {} is not valid JSON: {error}",
            path.display()
        ))
    })?;

    // 版本不认识时直接报错：若照旧读入再写回，可能把新版本里的字段丢掉。
    if config.schema_version != SCHEMA_VERSION {
        return Err(GitGuardError::InvalidInput(format!(
            "unsupported config schema version {} in {} (expected {})",
            config.schema_version,
            path.display(),
            SCHEMA_VERSION
        )));
    }

    // 手工编辑出的非法字段在这里就被拦下，错误信息带上字段路径。
    validate_config(&config).map_err(|error| match error {
        GitGuardError::InvalidInput(message) => GitGuardError::InvalidInput(format!(
            "config file {} is invalid: {message}",
            path.display()
        )),
        other => other,
    })?;

    Ok(config)
}

/// 把配置写到指定文件，供默认位置、桌面端与测试共用。
pub fn save_config_to(config: &AppConfig, path: &Path) -> Result<()> {
    // 写入边界同样校验形状：调用方绕过领域函数直接拼出的配置也不会落盘。
    validate_config(config)?;

    let dir = path.parent().ok_or_else(|| {
        GitGuardError::Internal(format!(
            "config path {} has no parent directory",
            path.display()
        ))
    })?;

    fs::create_dir_all(dir).map_err(|error| {
        GitGuardError::Io(format!(
            "could not create config directory {}: {error}",
            dir.display()
        ))
    })?;

    let json = serde_json::to_vec_pretty(config).map_err(|error| {
        GitGuardError::Internal(format!("could not serialize config to JSON: {error}"))
    })?;

    // 先清掉崩溃残留的临时文件，再写自己那一个（名字唯一，不会与别人共用 inode）。
    cleanup_stale_temp_files(dir);

    // 临时文件必须和正式文件在同一分区，rename 才能是原子替换。
    let temp_path = unique_temp_path(dir);

    if let Err(error) = write_file(&temp_path, &json) {
        // 写失败时清掉残留的临时文件，避免下次误读半截内容。
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(GitGuardError::Io(format!(
            "could not replace config file {}: {error}",
            path.display()
        )));
    }

    Ok(())
}

/// 生成本次写入专用的临时文件路径：进程 id 加一个只增不减的序号。
///
/// 同进程的两个线程也必须用不同文件，所以不能只用 pid。
fn unique_temp_path(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(
        "{TEMP_FILE_PREFIX}{}.{sequence}{TEMP_FILE_SUFFIX}",
        std::process::id()
    ))
}

/// 判断文件名是否是本模块写出的临时文件。
fn is_temp_file_name(name: &str) -> bool {
    name.starts_with(TEMP_FILE_PREFIX) && name.ends_with(TEMP_FILE_SUFFIX)
}

/// 清理崩溃残留的临时文件；只删明显陈旧的，正在写的那个不动。
///
/// 清理失败一律忽略：它只是卫生工作，不能让一次正常保存因为别人留下的垃圾而失败。
fn cleanup_stale_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_temp_file_name(name) {
            continue;
        }

        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= STALE_TEMP_FILE_AGE);

        if is_stale {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// 一次写出完整内容并刷盘；失败时把底层 IO 错误转成 [`GitGuardError::Io`]。
///
/// 配置里的 remote 快照保存 `git remote get-url --push` 的原始值，可能内嵌凭据，
/// 因此临时文件与最终文件都收紧到 `0600`（与审计、诊断导出一致），
/// 不再依赖 umask 默认权限。
fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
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

    // 先落盘再 rename，降低掉电或崩溃后拿到空文件的概率。
    file.sync_all().map_err(|error| {
        GitGuardError::Io(format!("could not flush {}: {error}", path.display()))
    })?;

    Ok(())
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

/// 非 Unix 平台没有 POSIX 权限位，跳过这一步。
#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
