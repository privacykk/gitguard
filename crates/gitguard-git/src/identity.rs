use std::path::{Path, PathBuf};

use gitguard_core::{GitGuardError, Result};

use crate::run::{run_git, stderr_text};

/// 一条身份配置项命中的 Git 配置层。
///
/// 只用于展示「预期值 vs 实际值」的差异；判不准就回 [`ConfigScope::Unknown`]，
/// 绝不猜一个具体层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    /// 仓库本地配置（`<git-dir>/config`）。
    Local,
    /// worktree 专属配置（`<git-dir>/config.worktree`）。
    Worktree,
    /// 用户全局配置。
    Global,
    /// 系统级配置。
    System,
    /// 命令行 `-c` 传入。
    CommandLine,
    /// 标准输入。
    StandardInput,
    /// 无法识别来源。
    Unknown,
}

impl ConfigScope {
    /// 稳定字符串形式，供桌面端与审计作为状态码使用。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Worktree => "worktree",
            Self::Global => "global",
            Self::System => "system",
            Self::CommandLine => "command_line",
            Self::StandardInput => "standard_input",
            Self::Unknown => "unknown",
        }
    }
}

/// 一条实际读到的身份配置（键、值与来源层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityConfigEntry {
    /// 配置键（`user.name` 或 `user.email`）。
    pub key: String,
    /// 配置值（原样，包含用户自己写的名字）。
    pub value: String,
    /// 该值来自哪一层。
    pub scope: ConfigScope,
}

/// 仓库当前「从 Git 配置里实际读到的」提交身份。
///
/// 注意：这是只读诊断结果，不代表新提交一定使用这两个值：环境变量、
/// `commit --author` 等运行时输入仍可覆盖；也不代表远端认证身份。
/// 读不到时字段为 `None`，调用方必须按「无法判断」处理。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectiveIdentity {
    /// 生效的 `user.name`（优先级最高一层的值）。
    pub name: Option<String>,
    /// 生效的 `user.email`（优先级最高一层的值）。
    pub email: Option<String>,
    /// 所有命中的层，按优先级从低到高排列（用于展示覆盖关系）。
    pub layers: Vec<IdentityConfigEntry>,
    /// 存在可能覆盖身份的环境变量（只记存在性，绝不记录值）。
    pub env_override: bool,
}

/// 可能覆盖提交身份或配置读取源的环境变量名。
const IDENTITY_ENV_VARS: [&str; 7] = [
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_COUNT",
];

/// 读取仓库当前生效的 `user.name` / `user.email` 及其配置来源。
///
/// 一次 `git config --get-regexp --show-origin` 拿到所有层；输出顺序就是 Git 的
/// 读取顺序（优先级从低到高），因此同一个键的最后一项就是生效值。
/// 命不中任何配置时 Git 以退码 1 结束，这不是错误：返回空结果，由调用方
/// 按「身份未配置」处理。真正的执行失败（仓库不可读、输出非 UTF-8）返回错误，
/// 调用方必须按「无法判断」处理，不能当成「配置正常」。
pub fn effective_identity(repo_path: &Path) -> Result<EffectiveIdentity> {
    let output = run_git(
        repo_path,
        &[
            "config",
            "--get-regexp",
            "--show-origin",
            IDENTITY_CONFIG_PATTERN,
        ],
    )
    .map_err(|error| GitGuardError::Internal(format!("could not read identity config: {error}")))?;
    // 退码 1 表示没有任何匹配项；其它非零退码是失败。
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(GitGuardError::Internal(format!(
            "could not read identity config: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git config output is not valid UTF-8".into()))?;

    let local_config = resolve_config_path(repo_path, "config")?;
    let worktree_config = resolve_config_path(repo_path, "config.worktree")?;
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from);

    let mut identity = EffectiveIdentity {
        env_override: IDENTITY_ENV_VARS
            .iter()
            .any(|name| std::env::var_os(name).is_some()),
        ..EffectiveIdentity::default()
    };
    for line in stdout.lines() {
        let Some(entry) = parse_identity_line(
            line,
            repo_path,
            &local_config,
            &worktree_config,
            home.as_deref(),
        ) else {
            continue;
        };
        // 输出按优先级递增，后出现的覆盖前面的。
        if entry.key == "user.name" {
            identity.name = Some(entry.value.clone());
        } else {
            identity.email = Some(entry.value.clone());
        }
        identity.layers.push(entry);
    }
    Ok(identity)
}

/// 仓库本地（`--local`）配置里的提交身份，用于「应用配置」前的展示与失败回滚。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalIdentity {
    /// 本地配置里的 `user.name`；没有配置时为 `None`。
    pub name: Option<String>,
    /// 本地配置里的 `user.email`；没有配置时为 `None`。
    pub email: Option<String>,
}

/// 读取仓库本地配置里的 `user.name` / `user.email`（`--local`）。
///
/// 只看仓库自己的配置文件，不读 global / system；未配置的键返回 `None`。
/// Git 读取失败（不是「没有配置」）返回错误，调用方必须按「无法判断」处理。
pub fn local_identity(repo_path: &Path) -> Result<LocalIdentity> {
    Ok(LocalIdentity {
        name: read_local_key(repo_path, "user.name")?,
        email: read_local_key(repo_path, "user.email")?,
    })
}

/// 只在仓库本地配置写入 `user.name` / `user.email`，返回写入前的本地值。
///
/// 这是 `gitguard-git` 唯一的写入口，只由桌面端「应用配置」在用户确认后调用：
/// - 只写 `--local`，绝不碰 global / system / worktree 配置；
/// - 写入过程中任一步失败都会先尝试把两个键恢复成写入前的值，再返回错误，
///   避免「改了一半」；
/// - 值以 `Command` 参数数组传给 Git，不经过 shell。
pub fn write_local_identity(repo_path: &Path, name: &str, email: &str) -> Result<LocalIdentity> {
    validate_local_value(name, "user.name", 120)?;
    validate_local_value(email, "user.email", 254)?;

    let before = local_identity(repo_path)?;
    if let Err(error) = write_local_key(repo_path, "user.name", name) {
        // 回滚失败也不掩盖原始错误：调用方拿到的是写入失败，仓库状态由回滚尽力恢复。
        let _ = restore_local_identity(repo_path, &before);
        return Err(error);
    }
    if let Err(error) = write_local_key(repo_path, "user.email", email) {
        let _ = restore_local_identity(repo_path, &before);
        return Err(error);
    }
    Ok(before)
}

/// 把本地身份恢复成给定快照：原本有值就写回，原本没有就删掉该键。
///
/// 只用于「应用配置」的失败回滚，不用于修改用户配置本身。
pub fn restore_local_identity(repo_path: &Path, before: &LocalIdentity) -> Result<()> {
    restore_local_key(repo_path, "user.name", before.name.as_deref())?;
    restore_local_key(repo_path, "user.email", before.email.as_deref())
}

/// 写入边界的形状校验：非空、长度受限、不含控制字符。
fn validate_local_value(value: &str, key: &str, max_bytes: usize) -> Result<()> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > max_bytes || trimmed.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(format!(
            "{key} must be non-empty, at most {max_bytes} bytes and free of control characters"
        )));
    }
    Ok(())
}

/// 读取一个本地配置键；退码 1 表示没有配置，不是错误。
fn read_local_key(repo_path: &Path, key: &str) -> Result<Option<String>> {
    let output = run_git(repo_path, &["config", "--local", "--get", key]).map_err(|error| {
        GitGuardError::Internal(format!("could not read the local {key}: {error}"))
    })?;
    if output.status.success() {
        let value = String::from_utf8(output.stdout).map_err(|_| {
            GitGuardError::Internal(format!("the local {key} value is not valid UTF-8"))
        })?;
        Ok(Some(value.trim().to_owned()))
    } else if output.status.code() == Some(1) {
        Ok(None)
    } else {
        Err(GitGuardError::Internal(format!(
            "could not read the local {key}: {}",
            stderr_text(&output)
        )))
    }
}

/// 写一个本地配置键（替换已有值）。
fn write_local_key(repo_path: &Path, key: &str, value: &str) -> Result<()> {
    let output = run_git(
        repo_path,
        &["config", "--local", "--replace-all", key, value],
    )
    .map_err(|error| {
        GitGuardError::Internal(format!("could not write the local {key}: {error}"))
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(GitGuardError::Internal(format!(
            "could not write the local {key}: {}",
            stderr_text(&output)
        )))
    }
}

/// 把本地键恢复成快照值；快照为空时删除该键（`--unset-all` 退码 5 表示本来就不存在）。
fn restore_local_key(repo_path: &Path, key: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(value) => write_local_key(repo_path, key, value),
        None => {
            let output = run_git(repo_path, &["config", "--local", "--unset-all", key]).map_err(
                |error| {
                    GitGuardError::Internal(format!("could not remove the local {key}: {error}"))
                },
            )?;
            if output.status.success() || output.status.code() == Some(5) {
                Ok(())
            } else {
                Err(GitGuardError::Internal(format!(
                    "could not remove the local {key}: {}",
                    stderr_text(&output)
                )))
            }
        }
    }
}

/// `git config` 的身份配置匹配模式：只取 `user.name` / `user.email`。
const IDENTITY_CONFIG_PATTERN: &str = "^user\\.(name|email)$";

/// 用 `git rev-parse --git-path <file>` 解析仓库级配置文件的绝对路径。
///
/// 解析失败或输出为空时返回 `None`：分类只能退化成 [`ConfigScope::Unknown`]，
/// 不影响值本身的读取。
fn resolve_config_path(repo_path: &Path, file: &str) -> Result<Option<PathBuf>> {
    let output = run_git(repo_path, &["rev-parse", "--git-path", file])
        .map_err(|error| GitGuardError::Internal(format!("could not resolve git path: {error}")))?;
    if !output.status.success() {
        return Ok(None);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let path = stdout.trim();
    if path.is_empty() {
        return Ok(None);
    }
    let resolved = PathBuf::from(path);
    Ok(Some(if resolved.is_absolute() {
        resolved
    } else {
        repo_path.join(resolved)
    }))
}

/// 解析 `<origin>\t<key> <value>` 行；不是身份配置键或形状不对时返回 `None`。
fn parse_identity_line(
    line: &str,
    repo_path: &Path,
    local_config: &Option<PathBuf>,
    worktree_config: &Option<PathBuf>,
    home: Option<&Path>,
) -> Option<IdentityConfigEntry> {
    let (origin, rest) = line.split_once('\t')?;
    let (key, value) = rest.split_once(' ')?;
    if key != "user.name" && key != "user.email" {
        return None;
    }
    Some(IdentityConfigEntry {
        key: key.to_owned(),
        value: value.trim().to_owned(),
        scope: classify_scope(origin, repo_path, local_config, worktree_config, home),
    })
}

/// 把 `--show-origin` 的原始标识归类到配置层。
///
/// Git 会把仓库内的配置写成相对路径（如 `file:.git/config`），先按仓库根目录
/// 拼成绝对路径，再抹平 `.` 段比较；认不出的来源一律 [`ConfigScope::Unknown`]。
fn classify_scope(
    origin: &str,
    repo_path: &Path,
    local_config: &Option<PathBuf>,
    worktree_config: &Option<PathBuf>,
    home: Option<&Path>,
) -> ConfigScope {
    if let Some(path) = origin.strip_prefix("file:") {
        let raw = Path::new(path);
        let candidate = if raw.is_absolute() {
            normalize_path(raw)
        } else {
            normalize_path(&repo_path.join(raw))
        };
        if local_config
            .as_deref()
            .map(normalize_path)
            .is_some_and(|local| same_path(&local, &candidate))
        {
            return ConfigScope::Local;
        }
        if worktree_config
            .as_deref()
            .map(normalize_path)
            .is_some_and(|worktree| same_path(&worktree, &candidate))
        {
            return ConfigScope::Worktree;
        }
        // 不在仓库配置里、又位于用户目录下的当成全局配置；
        // 完全不在用户目录下的当成系统级配置；用户目录未知时不猜。
        if let Some(home) = home {
            if candidate.starts_with(normalize_path(home)) {
                return ConfigScope::Global;
            }
            return ConfigScope::System;
        }
        return ConfigScope::Unknown;
    }
    if origin.starts_with("command line:") {
        return ConfigScope::CommandLine;
    }
    if origin.starts_with("standard input:") {
        return ConfigScope::StandardInput;
    }
    ConfigScope::Unknown
}

/// 抹平路径里的 `.` 与连续分隔符，用于同源不异写法的比较。
fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => continue,
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 判断两条路径是否指向同一个文件。
///
/// 先按字面比较，不等时再用 `canonicalize` 解符号链接（macOS 的 `/var` 与
/// `/private/var`、Linux 的临时目录都可能是这种写法）；两个都解不开时当作不同，
/// 宁可回 [`ConfigScope::Unknown`] 也不把来源归错层。
fn same_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
