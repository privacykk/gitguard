//! Git 操作层：把 GitGuard 需要的 Git 调用集中在一个 crate 里。
//!
//! 依赖方向是 `gitguard-git → gitguard-core`：本 crate 只负责读取仓库信息、
//! 列出待推送的提交、校验 ref 是否变化、判断对象祖先关系（仅用于风险提示），
//! 不做任何策略判断，不执行 push，也不依赖 Tauri、Vue 或数据库。
//!
//! 所有命令都通过 [`std::process::Command`] 的参数数组执行，不经过 shell；
//! 每个命令都设置 `GIT_TERMINAL_PROMPT=0`，避免在无人值守时卡在凭据输入上。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use gitguard_core::{CommitInfo, GitGuardError, RefUpdate, Result};

/// `git log` 字段分隔符：`\x1f`（unit separator，单元分隔符）几乎不会出现在提交信息里，
/// 用它分隔字段比用空格更可靠（作者名或标题本身可能包含空格）。
const FIELD_SEPARATOR: char = '\x1f';

/// `git log` 每行的字段顺序：完整 SHA、短 SHA、作者、ISO 8601 时间、标题。
const LOG_FORMAT: &str = "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%s";

/// 返回 `working_dir` 所在 Git 仓库的根目录（绝对路径）。
///
/// 通过 `git rev-parse --show-toplevel` 解析；`working_dir` 可以是仓库里的任意子目录。
/// 不是 Git 仓库、输出为空或输出不是 UTF-8 时返回 [`GitGuardError::Internal`]，
/// 调用方必须按失败处理，不能猜测一个默认目录继续执行。
pub fn repo_canonical_path(working_dir: &Path) -> Result<PathBuf> {
    let output = run_git(working_dir, &["rev-parse", "--show-toplevel"]).map_err(|error| {
        GitGuardError::Internal(format!("could not resolve repository root: {error}"))
    })?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not resolve repository root: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("repository root path is not valid UTF-8".into()))?;
    let path = stdout.trim();
    if path.is_empty() {
        return Err(GitGuardError::Internal(
            "git rev-parse --show-toplevel returned an empty path".into(),
        ));
    }

    Ok(PathBuf::from(path))
}

/// 返回仓库实际使用的 Hook 目录（绝对路径）。
///
/// 通过 `git rev-parse --git-path hooks` 解析，因此会尊重用户设置的 `core.hooksPath`；
/// 拿到相对路径时以 `repo_path` 为基准拼成绝对路径，避免调用方在错误的目录下找 Hook。
/// 命令失败、输出为空或不是 UTF-8 时返回 [`GitGuardError::Internal`]。
pub fn hooks_path(repo_path: &Path) -> Result<PathBuf> {
    let output = run_git(repo_path, &["rev-parse", "--git-path", "hooks"]).map_err(|error| {
        GitGuardError::Internal(format!("could not resolve hooks path: {error}"))
    })?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not resolve hooks path: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("hooks path is not valid UTF-8".into()))?;
    let path = stdout.trim();
    if path.is_empty() {
        return Err(GitGuardError::Internal(
            "git rev-parse --git-path hooks returned an empty path".into(),
        ));
    }

    let resolved = PathBuf::from(path);
    // `--git-path` 在部分场景下返回相对路径，必须相对仓库根目录解析。
    if resolved.is_absolute() {
        Ok(resolved)
    } else {
        Ok(repo_path.join(resolved))
    }
}

/// 列出从 `old_oid` 到 `new_oid` 之间、需要展示给用户的提交。
///
/// - `new_oid` 必须是合法的 40 位（SHA-1）或 64 位（SHA-256）十六进制对象 ID；
///   先校验再交给 Git，避免把未校验的外部输入当作命令行参数。
/// - `old_oid` 全零表示「远端还没有这个 ref」（新建分支），此时列出本地存在、
///   目标 remote 还没有的提交；否则列出 `old_oid..new_oid` 区间内的提交。
/// - `remote_name` 是 Git 传给 Hook 的 remote 名，用于排除「目标远端已有」的提交。
///   这里不能写死 `origin`：推送到 `upstream` 等远端时，用 `origin` 的跟踪分支排除
///   会把目标远端已有的提交也列进预览。名称为空时退化为排除所有 remote。
/// - Git 执行失败返回 [`GitGuardError::Internal`]；命令成功但没有输出时返回空列表。
pub fn list_commits(
    repo_path: &Path,
    remote_name: &str,
    old_oid: &str,
    new_oid: &str,
) -> Result<Vec<CommitInfo>> {
    let mut args: Vec<String> = vec!["log".into(), LOG_FORMAT.into()];
    args.extend(log_push_args(remote_name, old_oid, new_oid)?);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let output = run_git(repo_path, &args)
        .map_err(|error| GitGuardError::Internal(format!("could not list commits: {error}")))?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not list commits: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git log output is not valid UTF-8".into()))?;
    Ok(parse_commit_lines(&stdout))
}

/// 构造 `git log` 用来圈定「本次要推送的提交」范围的参数（不含子命令与 `--format`）。
///
/// 新建分支（`old_oid` 全零）用 `--not --remotes=<name>` 排除目标远端已有的提交；
/// 否则取 `old..new` 区间。两个 OID 都先校验形状再交给 Git。
fn log_push_args(remote_name: &str, old_oid: &str, new_oid: &str) -> Result<Vec<String>> {
    if !valid_oid(new_oid) {
        return Err(GitGuardError::InvalidInput(format!(
            "new object ID is invalid: {new_oid}"
        )));
    }

    let mut args: Vec<String> = Vec::new();
    if is_zero_oid(old_oid) {
        let remotes = if remote_name.is_empty() {
            "--remotes".to_string()
        } else {
            format!("--remotes={remote_name}")
        };
        args.extend([new_oid.to_string(), "--not".into(), remotes]);
    } else {
        if !valid_oid(old_oid) {
            return Err(GitGuardError::InvalidInput(format!(
                "old object ID is invalid: {old_oid}"
            )));
        }
        args.push(format!("{old_oid}..{new_oid}"));
    }
    Ok(args)
}

/// 收集本次 push 待推送提交的 committer 邮箱（去重、按字典序）。
///
/// 只读取提交元数据（committer email），用于把提交与已登记身份对应；这与 SSH /
/// HTTPS 的远端认证身份无关。删除远端 ref 的更新没有新内容，跳过。邮箱做
/// trim/小写归一化。Git 执行失败或输出非 UTF-8 时返回错误，调用方必须按
/// 「身份无法判断」处理，不能猜一个默认身份。
pub fn collect_committer_emails(
    repo_path: &Path,
    remote_name: &str,
    updates: &[RefUpdate],
) -> Result<Vec<String>> {
    let mut emails: Vec<String> = Vec::new();
    for update in updates {
        if update.is_deletion() {
            continue;
        }
        let mut args: Vec<String> = vec!["log".into(), "--format=%ce".into()];
        args.extend(log_push_args(
            remote_name,
            &update.remote_oid,
            &update.local_oid,
        )?);
        let owned: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run_git(repo_path, &owned).map_err(|error| {
            GitGuardError::Internal(format!("could not read committer emails: {error}"))
        })?;
        if !output.status.success() {
            return Err(GitGuardError::Internal(format!(
                "could not read committer emails: {}",
                stderr_text(&output)
            )));
        }

        let stdout = String::from_utf8(output.stdout)
            .map_err(|_| GitGuardError::Internal("git log output is not valid UTF-8".into()))?;
        for line in stdout.lines() {
            let email = line.trim().to_ascii_lowercase();
            if !email.is_empty() && !emails.contains(&email) {
                emails.push(email);
            }
        }
    }
    emails.sort();
    Ok(emails)
}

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

/// 一个 remote 的名称、推送 URL 与拉取 URL（都是 Git 输出的原始值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    /// remote 名称，如 `origin`。
    pub name: String,
    /// 推送 URL（`git remote get-url --push`）；与登记快照比较时由调用方做归一化。
    pub url: String,
    /// 拉取 URL（`git remote get-url`）；与推送 URL 相同时为 `None`。
    pub fetch_url: Option<String>,
}

/// 列出仓库配置的所有 remote 及其推送 / 拉取 URL，供桌面端刷新登记快照。
///
/// 不判断策略、不执行 push；`git remote` 失败或输出非 UTF-8 时返回错误。
pub fn list_remotes(repo_path: &Path) -> Result<Vec<RemoteInfo>> {
    let output = run_git(repo_path, &["remote"])
        .map_err(|error| GitGuardError::Internal(format!("could not list remotes: {error}")))?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not list remotes: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git remote output is not valid UTF-8".into()))?;
    let mut remotes = Vec::new();
    for line in stdout.lines() {
        let name = line.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(url) = push_url(repo_path, name)? {
            let fetch = fetch_url(repo_path, name)?;
            remotes.push(RemoteInfo {
                name: name.to_owned(),
                url: url.clone(),
                // 同一地址不必重复记录。
                fetch_url: fetch.filter(|fetch| *fetch != url),
            });
        }
    }
    Ok(remotes)
}

/// 返回指定 remote 的推送 URL；名称不存在（Git 非零退出或输出为空）时返回 `Ok(None)`。
///
/// remote 名是外部输入：拒绝空值、以 `-` 开头、含空白或 NUL 的名称，避免被 Git
/// 当成命令行选项。
pub fn push_url(repo_path: &Path, name: &str) -> Result<Option<String>> {
    remote_url(repo_path, name, true)
}

/// 返回指定 remote 的拉取 URL；语义与 [`push_url`] 一致。
pub fn fetch_url(repo_path: &Path, name: &str) -> Result<Option<String>> {
    remote_url(repo_path, name, false)
}

/// 读取 remote 的 URL；`push` 为 `true` 时取推送地址（`--push`）。
fn remote_url(repo_path: &Path, name: &str, push: bool) -> Result<Option<String>> {
    if name.is_empty()
        || name.starts_with('-')
        || name.contains('\0')
        || name.chars().any(char::is_whitespace)
    {
        return Err(GitGuardError::InvalidInput("remote name is invalid".into()));
    }

    let mut args: Vec<&str> = vec!["remote", "get-url"];
    if push {
        args.push("--push");
    }
    args.push(name);

    let output = run_git(repo_path, &args)
        .map_err(|error| GitGuardError::Internal(format!("could not read remote url: {error}")))?;
    // 非零退出通常意味着这个 remote 名不存在。
    if !output.status.success() {
        return Ok(None);
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git remote output is not valid UTF-8".into()))?;
    let url = stdout.trim();
    if url.is_empty() {
        Ok(None)
    } else {
        Ok(Some(url.to_owned()))
    }
}

/// 判断 `ancestor_oid` 是否是 `descendant_oid` 的祖先。
///
/// 用于识别「非快进更新」：目标远端已有的提交如果不在本地历史里，这次推送会
/// 改写远端历史（`--force`、`--force-with-lease` 或 refspec 里的 `+`）。
/// 两个 OID 都先校验形状；Git 无法回答（对象缺失、仓库异常）时返回错误，
/// 调用方必须按「无法判断」处理，不能当成普通的快进更新。
pub fn is_ancestor(repo_path: &Path, ancestor_oid: &str, descendant_oid: &str) -> Result<bool> {
    if !valid_oid(ancestor_oid) || !valid_oid(descendant_oid) {
        return Err(GitGuardError::InvalidInput(
            "object IDs must be 40 or 64 hexadecimal characters".into(),
        ));
    }

    let output = run_git(
        repo_path,
        &["merge-base", "--is-ancestor", ancestor_oid, descendant_oid],
    )?;
    match output.status.code() {
        // Git 用退出码表达结论：0 是祖先，1 不是，其它都是执行失败。
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(GitGuardError::Internal(format!(
            "could not compare object ancestry: {}",
            stderr_text(&output)
        ))),
    }
}

/// 本次 ref 更新是否会丢弃目标远端已有的提交（历史改写）。
///
/// 只用于界面上的风险提示，不参与任何放行判断：
/// - 新建与删除不是改写；
/// - tag 按约定不可变，更新已有 tag 一定会替换远端对象，按改写处理；
/// - 远端 OID 是本地 OID 的祖先时是快进，不是改写；
/// - 无法判断时按「可能改写」返回 `true`，宁可多提示一次，也不把未知情况
///   显示成普通更新。
pub fn rewrites_remote_history(repo_path: &Path, update: &RefUpdate) -> bool {
    if update.is_deletion() || update.is_creation() {
        return false;
    }
    // `merge-base --is-ancestor` 会把 annotated tag peel 成 commit，只看祖先关系
    // 会把「把 tag 强移到其后代」误判为快进；tag 更新没有快进语义，一律提示。
    if update.remote_ref.starts_with("refs/tags/") {
        return true;
    }

    !matches!(
        is_ancestor(repo_path, &update.remote_oid, &update.local_oid),
        Ok(true)
    )
}

/// 确认「用户看到并同意的 ref」在执行 push 前没有变化。
///
/// 对每个非删除的 ref 更新执行 `git rev-parse --verify <local_ref>`，与请求里的
/// `local_oid` 比较；只要有一个对不上（ref 被移动、重命名或删除），就返回
/// [`GitGuardError::InvalidInput`]，调用方必须放弃这次 push 并重新确认。
/// 删除远端 ref 时本地没有对应对象，直接跳过。
pub fn verify_push_preconditions(repo_path: &Path, ref_updates: &[RefUpdate]) -> Result<()> {
    for update in ref_updates {
        if update.is_deletion() {
            continue;
        }
        validate_ref_name(&update.local_ref)?;
        if !valid_oid(&update.local_oid) {
            return Err(GitGuardError::InvalidInput(format!(
                "ref {} has an invalid local object ID",
                update.local_ref
            )));
        }

        let output = run_git(
            repo_path,
            &["rev-parse", "--verify", update.local_ref.as_str()],
        )?;
        // 读取失败通常意味着 ref 已经被删除，和「值变了」一样都不能继续推送。
        if !output.status.success() {
            return Err(ref_changed(&update.local_ref));
        }

        let current = String::from_utf8(output.stdout)
            .map_err(|_| GitGuardError::Internal("git rev-parse output is not UTF-8".into()))?;
        if !current.trim().eq_ignore_ascii_case(&update.local_oid) {
            return Err(ref_changed(&update.local_ref));
        }
    }

    Ok(())
}

/// 「ref 在确认请求之后发生了变化」这一错误的唯一构造点，保证提示文案一致。
fn ref_changed(local_ref: &str) -> GitGuardError {
    GitGuardError::InvalidInput(format!(
        "ref {local_ref} has changed since confirmation request"
    ))
}

/// ref 名来自 Hook stdin，属于外部输入：拒绝空值、以 `-` 开头的值、内嵌 NUL，
/// 以及会被 refspec 语法误读的空白与 `:`。
/// 参数数组只能防止 shell 注入，以 `-` 开头的字符串仍可能被 Git 当成命令行选项。
fn validate_ref_name(local_ref: &str) -> Result<()> {
    if local_ref.is_empty()
        || local_ref.starts_with('-')
        || local_ref.contains('\0')
        || local_ref.contains(':')
        || local_ref.chars().any(char::is_whitespace)
    {
        return Err(GitGuardError::InvalidInput(
            "local ref name is invalid".into(),
        ));
    }
    Ok(())
}

/// OID 只接受 40 位（SHA-1）或 64 位（SHA-256）十六进制字符串。
/// 这里只校验形状，不校验对象是否真的存在于仓库中。
fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Git 用「全零 OID」表示该位置没有对象；空字符串不算全零，避免把非法输入误判为创建或删除。
fn is_zero_oid(oid: &str) -> bool {
    !oid.is_empty() && oid.bytes().all(|byte| byte == b'0')
}

/// 解析 `git log` 的全部输出，每行一条提交。
///
/// 字段数量不是 5 的行直接跳过：Git 的告警等杂散文本不应该让整个列表失败，
/// 也不应该被误当成一条提交展示给用户。
fn parse_commit_lines(stdout: &str) -> Vec<CommitInfo> {
    stdout.lines().filter_map(parse_commit_line).collect()
}

/// 解析单行提交记录；只有恰好 5 个非空字段才算合法。
fn parse_commit_line(line: &str) -> Option<CommitInfo> {
    let mut fields = line.split(FIELD_SEPARATOR);
    let sha = fields.next()?;
    let short_sha = fields.next()?;
    let author = fields.next()?;
    let timestamp = fields.next()?;
    let subject = fields.next()?;
    // 还有剩余字段说明分隔符数量不对，按坏行跳过。
    if fields.next().is_some() || sha.is_empty() {
        return None;
    }

    Some(CommitInfo {
        sha: sha.into(),
        short_sha: short_sha.into(),
        author: author.into(),
        timestamp: timestamp.into(),
        subject: subject.into(),
    })
}

/// 在 `repo_path` 中执行 git 并返回原始输出。
///
/// 参数以数组形式传入，Git 不经过 shell，因此 ref、路径里的特殊字符不会被解释。
/// `GIT_TERMINAL_PROMPT=0` 让 Git 在需要凭据时立即失败，而不是等待交互输入。
fn run_git(repo_path: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .args(args)
        .current_dir(repo_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| GitGuardError::Io(format!("failed to execute git: {error}")))
}

/// 取出 Git 的 stderr 作为可读错误信息；stderr 为空时退化为退出状态。
fn stderr_text(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("git exited with {}", output.status)
    } else {
        trimmed.to_owned()
    }
}

// 单元测试既覆盖纯函数，也会在 `tempfile` 临时仓库里执行真实 Git，
// 不访问网络、不读取用户全局/系统 Git 配置。
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;

    const ZERO_OID: &str = "0000000000000000000000000000000000000000";
    const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// 一套隔离的临时 Git 仓库夹具；`_temp` 只用于保持临时目录存活。
    struct TestRepo {
        _temp: TempDir,
        root: PathBuf,
    }

    impl TestRepo {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("create temporary test directory");
            let root = temp.path().join("repo");
            fs::create_dir(&root).expect("create repository directory");
            git(&root, &["init", "-b", "main"]);
            git(&root, &["config", "user.name", "GitGuard Test"]);
            git(&root, &["config", "user.email", "gitguard@example.invalid"]);
            Self { _temp: temp, root }
        }

        /// 产生一次提交并返回它的完整 SHA，方便测试里构造 OID。
        fn commit(&self, subject: &str) -> String {
            fs::write(self.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
            git(&self.root, &["add", "file.txt"]);
            git(&self.root, &["commit", "-m", subject]);
            git_stdout(&self.root, &["rev-parse", "HEAD"])
                .trim()
                .to_owned()
        }

        /// 创建一个空的 bare remote，命名为 `name`，便于测试多个远端。
        fn add_bare_remote(&self, name: &str) -> PathBuf {
            let remote = self._temp.path().join(format!("{name}.git"));
            let remote_path = remote.to_str().expect("UTF-8 remote path");
            git(self._temp.path(), &["init", "--bare", remote_path]);
            git(&self.root, &["remote", "add", name, remote_path]);
            remote
        }

        /// 创建一个空的 bare remote，并命名为 `origin`。
        fn add_bare_origin(&self) -> PathBuf {
            self.add_bare_remote("origin")
        }
    }

    /// 运行 Git 并返回原始输出；三个环境变量把用户配置与交互提示隔离掉。
    fn try_git(cwd: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .expect("execute git")
    }

    /// 运行 Git 并要求成功，失败时输出 stderr 便于定位。
    fn git(cwd: &Path, args: &[&str]) {
        let output = try_git(cwd, args);
        assert!(
            output.status.success(),
            "git {args:?} failed:\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// 运行 Git 并要求成功，返回 UTF-8 stdout。
    fn git_stdout(cwd: &Path, args: &[&str]) -> String {
        let output = try_git(cwd, args);
        assert!(
            output.status.success(),
            "git {args:?} failed:\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("git stdout should be UTF-8")
    }

    /// 构造一条指向 `local_ref` 的 ref 更新，远端 OID 用全零表示新建。
    fn ref_update(local_ref: &str, local_oid: &str) -> RefUpdate {
        RefUpdate {
            local_ref: local_ref.into(),
            local_oid: local_oid.into(),
            remote_ref: local_ref.into(),
            remote_oid: ZERO_OID.into(),
        }
    }

    #[test]
    fn valid_oid_accepts_sha1_and_sha256_lengths() {
        assert!(valid_oid(OID_A));
        assert!(valid_oid(&"0123456789abcdef".repeat(4)));
        assert!(!valid_oid(""));
        assert!(!valid_oid(&"a".repeat(39)));
        assert!(!valid_oid(&"a".repeat(41)));
        assert!(!valid_oid(&"g".repeat(40)));
    }

    #[test]
    fn zero_oid_requires_non_empty_all_zero_string() {
        assert!(is_zero_oid(ZERO_OID));
        assert!(is_zero_oid(&"0".repeat(64)));
        assert!(!is_zero_oid(""));
        assert!(!is_zero_oid(&format!("{}1", "0".repeat(39))));
        assert!(!is_zero_oid(OID_A));
    }

    #[test]
    fn parses_commit_lines_and_skips_malformed_rows() {
        // 两行合法记录之间混入普通文本、空行和字段数量不对的行，都应被跳过。
        let stdout = format!(
            "{OID_A}\x1faaaaaaa\x1fAlice\x1f2026-10-24T09:30:00+08:00\x1ffeat: first\n\
             not a commit line\n\
             {OID_B}\x1fbbbbbbb\x1fBob\x1f2026-10-24T10:00:00+08:00\x1ffix: second\n\
             extra\x1ffields\x1fare\x1fignored\x1fhere\x1fand-more\n\
             \n"
        );

        let commits = parse_commit_lines(&stdout);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].sha, OID_A);
        assert_eq!(commits[0].short_sha, "aaaaaaa");
        assert_eq!(commits[0].author, "Alice");
        assert_eq!(commits[0].subject, "feat: first");
        assert_eq!(commits[1].sha, OID_B);
        assert_eq!(commits[1].timestamp, "2026-10-24T10:00:00+08:00");
        assert_eq!(commits[1].subject, "fix: second");
    }

    #[test]
    fn resolves_repository_root_from_a_subdirectory() {
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let nested = repo.root.join("nested/deeper");
        fs::create_dir_all(&nested).expect("create nested directory");

        let resolved = repo_canonical_path(&nested).expect("resolve repository root");
        // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
        assert_eq!(
            resolved.canonicalize().expect("canonicalize resolved root"),
            repo.root
                .canonicalize()
                .expect("canonicalize expected root")
        );
    }

    #[test]
    fn resolves_the_hooks_directory_inside_the_repository() {
        let repo = TestRepo::new();
        repo.commit("initial commit");

        let hooks = hooks_path(&repo.root).expect("resolve hooks path");
        assert!(hooks.is_absolute(), "Hook 目录必须是绝对路径");
        assert_eq!(
            hooks.file_name().and_then(|name| name.to_str()),
            Some("hooks")
        );
        // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
        assert!(hooks
            .canonicalize()
            .expect("canonicalize hooks path")
            .starts_with(repo.root.canonicalize().expect("canonicalize root")));
    }

    #[test]
    fn non_repository_directory_reports_internal_error() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let error = repo_canonical_path(temp.path()).expect_err("not a git repository");
        assert!(matches!(error, GitGuardError::Internal(_)));
    }

    #[test]
    fn hooks_path_follows_a_core_hooks_path_override() {
        // M7 边界：用户把 `core.hooksPath` 指向仓库外的目录（常见于用户级共享
        // hooks 目录）时，解析结果必须是该目录本身，而不是 `.git/hooks`。
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let shared = repo._temp.path().join("shared-hooks");
        fs::create_dir_all(&shared).expect("create shared hooks directory");
        git(
            &repo.root,
            &[
                "config",
                "core.hooksPath",
                shared.to_str().expect("UTF-8 hooks path"),
            ],
        );

        let hooks = hooks_path(&repo.root).expect("resolve hooks path");
        // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
        assert_eq!(
            hooks.canonicalize().expect("canonicalize resolved hooks"),
            shared
                .canonicalize()
                .expect("canonicalize shared directory")
        );
    }

    #[test]
    fn lists_commits_between_two_oids() {
        let repo = TestRepo::new();
        let first = repo.commit("initial commit");
        let second = repo.commit("second commit");

        let commits = list_commits(&repo.root, "origin", &first, &second).expect("list commits");
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].sha, second);
        assert_eq!(commits[0].subject, "second commit");
        assert!(!commits[0].short_sha.is_empty());
        assert!(commits[0].timestamp.contains('T'));
    }

    #[test]
    fn lists_all_commits_for_a_new_branch() {
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let head = repo.commit("second commit");
        repo.add_bare_origin();

        let commits = list_commits(&repo.root, "origin", ZERO_OID, &head).expect("list commits");
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].subject, "second commit");
        assert_eq!(commits[1].subject, "initial commit");
    }

    #[test]
    fn new_branch_listing_excludes_commits_the_target_remote_already_has() {
        // 回归：曾经写死 `--remotes=origin`，推送到 upstream 时会把目标远端已有的提交
        // 也列进预览，用户看到的「待推送内容」与实际推送范围不一致。
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let head = repo.commit("second commit");
        repo.add_bare_remote("origin");
        repo.add_bare_remote("upstream");
        // upstream 已经拥有全部历史，origin 还是空的。
        git(&repo.root, &["push", "upstream", "main"]);

        let on_origin = list_commits(&repo.root, "origin", ZERO_OID, &head).expect("list commits");
        assert_eq!(on_origin.len(), 2, "origin 没有任何提交，应全部列为待推送");

        let on_upstream =
            list_commits(&repo.root, "upstream", ZERO_OID, &head).expect("list commits");
        assert!(
            on_upstream.is_empty(),
            "upstream 上已有的提交不得再出现在待推送列表: {on_upstream:?}"
        );
    }

    #[test]
    fn rejects_malformed_oids_before_running_git() {
        let repo = TestRepo::new();
        repo.commit("initial commit");

        assert!(matches!(
            list_commits(&repo.root, "origin", ZERO_OID, "not-an-oid"),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            list_commits(&repo.root, "origin", "not-an-oid", OID_B),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn detects_whether_one_commit_is_an_ancestor_of_another() {
        let repo = TestRepo::new();
        let base = repo.commit("base commit");
        let next = repo.commit("next commit");

        assert!(is_ancestor(&repo.root, &base, &next).expect("ancestry should resolve"));
        assert!(!is_ancestor(&repo.root, &next, &base).expect("ancestry should resolve"));
        // 对象不存在时 Git 无法给出结论，必须报错而不是猜一个答案。
        assert!(matches!(
            is_ancestor(&repo.root, OID_A, &next),
            Err(GitGuardError::Internal(_))
        ));
        assert!(matches!(
            is_ancestor(&repo.root, "not-an-oid", &next),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn flags_only_non_fast_forward_updates_as_history_rewrites() {
        let repo = TestRepo::new();
        let base = repo.commit("base commit");
        // 从 base 分叉出另一条历史，模拟远端已有本地没有的提交。
        git(&repo.root, &["checkout", "-b", "remote-only", &base]);
        let remote = repo.commit("remote only commit");
        git(&repo.root, &["checkout", "main"]);
        let local = repo.commit("local only commit");

        let fast_forward = RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: local.clone(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: base.clone(),
        };
        assert!(!rewrites_remote_history(&repo.root, &fast_forward));

        let rewrite = RefUpdate {
            remote_oid: remote.clone(),
            ..fast_forward.clone()
        };
        assert!(rewrites_remote_history(&repo.root, &rewrite));

        // 新建与删除不会丢弃远端提交。
        let creation = RefUpdate {
            remote_oid: ZERO_OID.into(),
            ..fast_forward.clone()
        };
        assert!(!rewrites_remote_history(&repo.root, &creation));

        let deletion = RefUpdate {
            local_ref: "(delete)".into(),
            local_oid: ZERO_OID.into(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: remote,
        };
        assert!(!rewrites_remote_history(&repo.root, &deletion));
    }

    #[test]
    fn treats_every_tag_update_as_a_history_rewrite() {
        // annotated tag 会被 peel 成 commit：只比祖先关系时，「把 tag 强移到后代」
        // 会被误判为快进。tag 更新一定会替换远端对象，必须提示改写。
        let repo = TestRepo::new();
        let base = repo.commit("base commit");
        let next = repo.commit("next commit");
        git(&repo.root, &["tag", "-a", "v1", "-m", "v1", &base]);
        git(&repo.root, &["tag", "-a", "v2", "-m", "v2", &next]);
        let old = git_stdout(&repo.root, &["rev-parse", "refs/tags/v1"])
            .trim()
            .to_owned();
        let new = git_stdout(&repo.root, &["rev-parse", "refs/tags/v2"])
            .trim()
            .to_owned();
        assert!(
            is_ancestor(&repo.root, &old, &new).expect("tags should peel to commits"),
            "前提：两个 tag 指向的 commit 是祖先关系"
        );

        let update = RefUpdate {
            local_ref: "refs/tags/v2".into(),
            local_oid: new,
            remote_ref: "refs/tags/v2".into(),
            remote_oid: old,
        };
        assert!(rewrites_remote_history(&repo.root, &update));
    }

    #[test]
    fn unknown_ancestry_is_treated_as_a_rewrite_risk() {
        // 远端 OID 在本地缺失时无法判断，用于展示时按「可能改写」处理。
        let repo = TestRepo::new();
        let head = repo.commit("initial commit");
        let update = RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: head,
            remote_ref: "refs/heads/main".into(),
            remote_oid: OID_A.into(),
        };

        assert!(rewrites_remote_history(&repo.root, &update));
    }

    #[test]
    fn verify_preconditions_accepts_unchanged_refs_and_skips_deletions() {
        let repo = TestRepo::new();
        let head = repo.commit("initial commit");
        let updates = [
            ref_update("refs/heads/main", &head),
            ref_update("(delete)", ZERO_OID),
        ];

        verify_push_preconditions(&repo.root, &updates).expect("preconditions should hold");
    }

    #[test]
    fn verify_preconditions_rejects_a_ref_that_moved() {
        let repo = TestRepo::new();
        let stale = repo.commit("initial commit");
        repo.commit("second commit");

        let error = verify_push_preconditions(&repo.root, &[ref_update("refs/heads/main", &stale)])
            .expect_err("stale ref must be rejected");
        assert!(matches!(error, GitGuardError::InvalidInput(_)));
        assert!(error
            .to_string()
            .contains("has changed since confirmation request"));
    }

    #[test]
    fn verify_preconditions_rejects_missing_refs_and_option_like_names() {
        let repo = TestRepo::new();
        repo.commit("initial commit");

        let missing = ref_update("refs/heads/does-not-exist", OID_A);
        assert!(matches!(
            verify_push_preconditions(&repo.root, &[missing]),
            Err(GitGuardError::InvalidInput(_))
        ));

        // 以 `-` 开头的 ref 名可能被 Git 当成选项，必须在执行前拒绝。
        let injected = ref_update("--help", OID_A);
        assert!(matches!(
            verify_push_preconditions(&repo.root, &[injected]),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    /// 以指定 committer 邮箱产生一次提交。
    fn commit_as(repo: &TestRepo, subject: &str, email: &str) {
        fs::write(repo.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
        git(&repo.root, &["add", "file.txt"]);
        git(
            &repo.root,
            &[
                "-c",
                &format!("user.email={email}"),
                "commit",
                "-m",
                subject,
            ],
        );
    }

    #[test]
    fn collect_committer_emails_returns_sorted_distinct_emails() {
        let repo = TestRepo::new();
        repo.add_bare_origin();
        commit_as(&repo, "first", "Alice@Example.com");
        commit_as(&repo, "second", "bob@example.com");
        let head = git_stdout(&repo.root, &["rev-parse", "HEAD"])
            .trim()
            .to_owned();

        let updates = [ref_update("refs/heads/main", &head)];
        let emails =
            collect_committer_emails(&repo.root, "origin", &updates).expect("collect emails");
        assert_eq!(
            emails,
            vec![
                "alice@example.com".to_string(),
                "bob@example.com".to_string()
            ],
            "应去重、trim 并小写归一化后排序"
        );
    }

    #[test]
    fn collect_committer_emails_skips_deletions_and_reports_errors_for_bad_oids() {
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let deletion = RefUpdate {
            local_ref: "(delete)".into(),
            local_oid: ZERO_OID.into(),
            remote_ref: "refs/heads/main".into(),
            remote_oid: OID_A.into(),
        };
        assert!(collect_committer_emails(&repo.root, "origin", &[deletion])
            .expect("deletion has no new content")
            .is_empty());

        // 非法 local OID 在调用 Git 前就被拒绝。
        let bad = ref_update("refs/heads/main", "not-an-oid");
        assert!(matches!(
            collect_committer_emails(&repo.root, "origin", &[bad]),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn lists_remotes_with_their_push_urls() {
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let origin = repo.add_bare_origin();
        let upstream = repo.add_bare_remote("upstream");

        let remotes = list_remotes(&repo.root).expect("list remotes");
        assert_eq!(remotes.len(), 2);
        let find = |name: &str| remotes.iter().find(|remote| remote.name == name).cloned();
        let origin_path = origin.to_str().expect("UTF-8 path").to_owned();
        let upstream_path = upstream.to_str().expect("UTF-8 path").to_owned();
        assert_eq!(find("origin").map(|remote| remote.url), Some(origin_path));
        assert_eq!(
            find("upstream").map(|remote| remote.url),
            Some(upstream_path.clone())
        );
        // 没单独配 pushurl 时，拉取地址不重复记录。
        assert_eq!(find("upstream").and_then(|remote| remote.fetch_url), None);

        // 给 upstream 配一个只读的推送地址：两个 URL 必须分开报出。
        git(
            &repo.root,
            &[
                "remote",
                "set-url",
                "--push",
                "upstream",
                "https://example.invalid/mirror.git",
            ],
        );
        let remotes = list_remotes(&repo.root).expect("list remotes after pushurl");
        let upstream = remotes
            .iter()
            .find(|remote| remote.name == "upstream")
            .expect("upstream should be listed");
        assert_eq!(
            upstream.url, "https://example.invalid/mirror.git",
            "url 字段始终是推送地址"
        );
        assert_eq!(upstream.fetch_url.as_deref(), Some(upstream_path.as_str()));
    }

    #[test]
    fn effective_identity_reads_local_layer_and_reports_its_scope() {
        let repo = TestRepo::new();
        let identity = effective_identity(&repo.root).expect("read identity config");

        // 仓库本地层必须被读到，且归类为 Local（不依赖开发者自己的全局配置）。
        let local_email = identity
            .layers
            .iter()
            .find(|entry| entry.key == "user.email" && entry.scope == ConfigScope::Local);
        assert_eq!(
            local_email.map(|entry| entry.value.as_str()),
            Some("gitguard@example.invalid"),
            "本地配置应被读到并归类为 local"
        );
        let local_name = identity
            .layers
            .iter()
            .find(|entry| entry.key == "user.name" && entry.scope == ConfigScope::Local);
        assert_eq!(
            local_name.map(|entry| entry.value.as_str()),
            Some("GitGuard Test")
        );

        // 生效值等于该键优先级最高（最后出现）的那一层，这是本层的不变量。
        let last_email = identity
            .layers
            .iter()
            .rfind(|entry| entry.key == "user.email")
            .expect("email layer");
        assert_eq!(identity.email.as_deref(), Some(last_email.value.as_str()));
    }

    #[test]
    fn effective_identity_reports_no_local_layer_after_unset() {
        // 本地配置被 unset 后不能再报出 Local 层；这防止「拿旧缓存或拿全局值
        // 当成仓库级配置」这类误判。
        let repo = TestRepo::new();
        git(
            &repo.root,
            &["config", "--local", "--unset-all", "user.name"],
        );
        git(
            &repo.root,
            &["config", "--local", "--unset-all", "user.email"],
        );

        let identity = effective_identity(&repo.root).expect("read identity config");
        assert!(identity
            .layers
            .iter()
            .all(|entry| entry.scope != ConfigScope::Local));
    }

    #[test]
    fn parses_identity_lines_and_classifies_origins() {
        let repo = Path::new("/repos/a");
        let local = Some(PathBuf::from("/repos/a/.git/config"));
        let worktree = Some(PathBuf::from("/repos/a/.git/worktrees/w/config.worktree"));
        let home = Path::new("/Users/dev");

        // Git 对仓库内配置给的是相对路径，必须按仓库根目录解析后才能识别为 local。
        let entry = parse_identity_line(
            "file:.git/config\tuser.name Ada Lovelace",
            repo,
            &local,
            &worktree,
            Some(home),
        )
        .expect("local entry should parse");
        assert_eq!(entry.key, "user.name");
        assert_eq!(entry.value, "Ada Lovelace", "值里的空格必须保留");
        assert_eq!(entry.scope, ConfigScope::Local);

        let entry = parse_identity_line(
            "file:/Users/dev/.gitconfig\tuser.email ada@example.com",
            repo,
            &local,
            &worktree,
            Some(home),
        )
        .expect("global entry should parse");
        assert_eq!(entry.scope, ConfigScope::Global);

        let entry = parse_identity_line(
            "file:/etc/gitconfig\tuser.name ci",
            repo,
            &local,
            &worktree,
            Some(home),
        )
        .expect("system entry should parse");
        assert_eq!(entry.scope, ConfigScope::System);
        // 用户目录未知时不猜全局还是系统。
        assert_eq!(
            parse_identity_line(
                "file:/etc/gitconfig\tuser.name ci",
                repo,
                &local,
                &worktree,
                None,
            )
            .expect("entry")
            .scope,
            ConfigScope::Unknown
        );

        assert_eq!(
            parse_identity_line(
                "command line:\tuser.name x",
                repo,
                &local,
                &worktree,
                Some(home),
            )
            .expect("entry")
            .scope,
            ConfigScope::CommandLine
        );
        assert_eq!(
            parse_identity_line(
                "blob:abc123\tuser.email a@b.c",
                repo,
                &local,
                &worktree,
                Some(home)
            )
            .expect("entry")
            .scope,
            ConfigScope::Unknown
        );

        // 非身份键、缺 TAB 分隔、缺值的行都直接丢弃。
        assert!(parse_identity_line(
            "file:.git/config\tcore.editor vim",
            repo,
            &local,
            &worktree,
            Some(home)
        )
        .is_none());
        assert!(parse_identity_line("no tab here", repo, &local, &worktree, Some(home)).is_none());
        assert!(parse_identity_line(
            "file:.git/config\tuser.name",
            repo,
            &local,
            &worktree,
            Some(home)
        )
        .is_none());
    }

    #[test]
    fn classifies_worktree_config_as_worktree_scope() {
        let repo = Path::new("/repos/a");
        let local = Some(PathBuf::from("/repos/a/.git/config"));
        let worktree = Some(PathBuf::from("/repos/a/.git/worktrees/w/config.worktree"));
        assert_eq!(
            classify_scope(
                "file:/repos/a/.git/worktrees/w/config.worktree",
                repo,
                &local,
                &worktree,
                Some(Path::new("/Users/dev")),
            ),
            ConfigScope::Worktree
        );
        // 写法不同但指向同一个文件（带 `.` 段）也应识别为 local。
        assert_eq!(
            classify_scope(
                "file:/repos/a/./.git/config",
                repo,
                &local,
                &worktree,
                Some(Path::new("/Users/dev")),
            ),
            ConfigScope::Local
        );
    }

    #[test]
    fn push_url_returns_none_for_missing_remote_and_rejects_bad_names() {
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let origin = repo.add_bare_origin();

        assert_eq!(
            push_url(&repo.root, "origin").expect("read origin url"),
            Some(origin.to_str().expect("UTF-8 path").to_owned())
        );
        assert_eq!(
            push_url(&repo.root, "nope").expect("missing remote is not an error"),
            None
        );
        assert!(matches!(
            push_url(&repo.root, "--help"),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            push_url(&repo.root, "has space"),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn linked_worktree_shares_the_common_hooks_directory() {
        // M7 边界：linked worktree 的 `--git-path hooks` 必须解析到主仓库的公共
        // hooks 目录，装一次 Hook 对所有 worktree 同时生效。
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let worktree = repo._temp.path().join("wt");
        git(&repo.root, &["worktree", "add", "../wt", "-b", "wt-branch"]);

        let main_hooks = hooks_path(&repo.root).expect("resolve main hooks path");
        let worktree_hooks = hooks_path(&worktree).expect("resolve worktree hooks path");
        // macOS 的临时目录位于符号链接下，两边都做一次 canonicalize 再比较。
        assert_eq!(
            worktree_hooks
                .canonicalize()
                .expect("canonicalize worktree hooks"),
            main_hooks.canonicalize().expect("canonicalize main hooks")
        );
    }

    #[test]
    fn repo_canonical_path_resolves_a_worktree_to_its_own_toplevel() {
        // M7 边界：worktree 下 `--show-toplevel` 返回 worktree 自己的根而非主仓库，
        // 因此 worktree 推送到未登记路径时只能落回全局默认（已验证）。
        let repo = TestRepo::new();
        repo.commit("initial commit");
        let worktree = repo._temp.path().join("wt-top");
        git(
            &repo.root,
            &["worktree", "add", "../wt-top", "-b", "wt-top-branch"],
        );

        let resolved = repo_canonical_path(&worktree).expect("resolve worktree root");
        assert_eq!(
            resolved.canonicalize().expect("canonicalize worktree root"),
            worktree
                .canonicalize()
                .expect("canonicalize expected worktree")
        );
    }
}
