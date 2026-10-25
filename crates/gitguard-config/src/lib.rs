//! 本地 JSON 配置层：保存应用级设置，以及「哪些仓库启用了推送确认」的登记表。
//!
//! 这一层只做一件事：把结构体安全地写到磁盘、再完整读回来。
//! 它不做策略判断、不弹窗、不执行 Git 命令，也不访问网络；
//! 依赖方向是 `gitguard-config → gitguard-core`。
//!
//! 配置文件位置由 [`config_dir`] 计算：
//! - macOS：`~/Library/Application Support/dev.gitguard.desktop/`
//! - Linux：`$XDG_CONFIG_HOME/gitguard/`（未设置 `XDG_CONFIG_HOME` 时是 `~/.config/gitguard/`）
//! - Windows：`%APPDATA%\gitguard\`
//!
//! 注意：配置缺失或损坏时本层只负责如实返回默认值或错误，
//! 真正的「是否放行 push」由 Rust 策略层决定，界面与本层都不是安全边界。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use gitguard_core::{Decision, GitGuardError, Result};
use serde::{Deserialize, Serialize};

/// 配置文件格式版本。只有在结构发生不兼容变化时才递增。
pub const SCHEMA_VERSION: u32 = 1;

/// 配置文件名，固定放在 [`config_dir`] 目录下。
const CONFIG_FILE_NAME: &str = "config.json";

/// 写入时使用的临时文件名；与正式文件同目录，才能用一次 rename 完成替换。
const TEMP_FILE_NAME: &str = ".config.json.tmp";

/// 整个应用的配置根对象，对应磁盘上的 `config.json`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    /// 配置格式版本，目前固定为 [`SCHEMA_VERSION`]。
    pub schema_version: u32,
    /// 全局设置：决定「未登记仓库」是否拦截，以及确认超时。
    pub global: GlobalConfig,
    /// 已登记的仓库列表；每条记录自己的开关决定是否拦截，不再参考 `global`。
    pub repositories: Vec<RepoConfig>,
    /// 已登记的提交身份（`user.name` / `user.email`）。
    ///
    /// 这只是提交元数据的登记表，与 SSH / HTTPS 的远端认证身份无关，
    /// 也不保存任何凭据。
    #[serde(default)]
    pub identities: Vec<IdentityConfig>,
}

/// 全局设置：影响紧急开关、确认超时与「没有登记过的仓库」的默认行为。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalConfig {
    /// 未登记的仓库是否需要推送确认；登记过的仓库只看自己的开关。
    ///
    /// 默认关闭：未登记意味着用户没在桌面端明确添加过这个仓库，此时不拦截，
    /// 避免安装后所有仓库的 push 都被卡住。旧配置里的 `default_push_confirmation`
    /// 仍可读取，保存时会写成新键。
    #[serde(alias = "default_push_confirmation")]
    pub require_confirmation_for_unregistered_repositories: bool,
    /// 等待用户确认的超时时间（秒），超时按拒绝处理。
    pub confirmation_timeout_seconds: u64,
    /// 紧急禁用：开启后所有 push 一律拒绝（策略链的最高优先级）。
    ///
    /// 旧配置文件里没有这个字段，读取时默认 `false`。
    #[serde(default)]
    pub emergency_push_disabled: bool,
    /// 显式禁止推送的身份 id 清单（全局）。
    ///
    /// 命中时策略层直接 Deny；旧配置没有这个字段，读取时默认为空。
    #[serde(default)]
    pub denied_identity_ids: Vec<String>,
    /// 全局默认提交身份 id；只作用于「继承模式」的仓库。
    ///
    /// 修改默认身份绝不回写任何仓库的本地绑定或 Git 配置；
    /// 显式绑定的仓库不受影响。旧配置没有这个字段，读取时为 `None`。
    #[serde(default)]
    pub default_identity_id: Option<String>,
}

/// 单个仓库的配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RepoConfig {
    /// 仓库的稳定标识（UUID v4）。仓库被移动或改名时它不变。
    pub repository_id: String,
    /// 仓库的规范路径，用于把用户的目录匹配到这条记录。
    pub canonical_path: String,
    /// 这个仓库是否启用推送确认。
    ///
    /// 登记过的仓库只按这个字段判断，全局设置不参与，也不会被“继承”后覆盖。
    pub push_confirmation_enabled: bool,
    /// Hook 的安装状态；这里只保存状态，不执行任何安装或修复动作。
    #[serde(default)]
    pub hook_status: HookStatus,
    /// 绑定的提交身份 id（`user.email` 登记表）；`None` 表示未绑定。
    ///
    /// 绑定只影响策略匹配，不构成远端认证。
    #[serde(default)]
    pub bound_identity_id: Option<String>,
    /// 身份绑定模式：继承全局默认，还是显式绑定到某个身份。
    ///
    /// 旧配置没有这个字段，读取时默认 [`BindingMode::Inherit`]。
    #[serde(default)]
    pub binding_mode: BindingMode,
    /// 分支规则（显式允许 / 禁止 / 强制确认），由策略层按优先级结算。
    #[serde(default)]
    pub branch_rules: Vec<BranchRuleConfig>,
    /// remote 快照：登记 / 同步时记录的名称与 URL；空列表表示从未同步过。
    #[serde(default)]
    pub remotes: Vec<RemoteRecord>,
}

/// 一条分支规则的持久化形状：模式串 + 显式决策。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRuleConfig {
    /// glob 模式（匹配 remote_ref），写入前必须经 `gitguard_policy::validate_branch_pattern` 校验。
    pub pattern: String,
    /// 命中后的决策；只接受 allow / deny / confirm 三种显式取值。
    pub decision: Decision,
}

/// 提交身份的启用状态。
///
/// 删除一律走软删除思路：被引用的身份先停用，避免历史绑定关系瞬间悬空。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum IdentityStatus {
    /// 正常可用，可被仓库显式绑定。
    #[default]
    Active,
    /// 已停用：不再接受新的绑定，已有显式绑定会被标记为「绑定失效」。
    Disabled,
}

/// 仓库与提交身份的绑定模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BindingMode {
    /// 继承全局默认身份（`global.default_identity_id`）。
    #[default]
    Inherit,
    /// 显式绑定到 `bound_identity_id`；不受全局默认身份变化影响。
    Explicit,
}

/// 提交身份登记记录（committer 元数据，不是远端认证凭据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityConfig {
    /// 身份的稳定标识（UUID v4）。
    pub identity_id: String,
    /// 展示名（用户起的别名，可空）。
    #[serde(default)]
    pub label: String,
    /// `user.name` 值。
    pub name: String,
    /// `user.email` 值；匹配 committer email 时按大小写不敏感比较。
    pub email: String,
    /// 启用状态；旧配置读取时默认 [`IdentityStatus::Active`]。
    #[serde(default)]
    pub status: IdentityStatus,
    /// 创建时间（Unix epoch 秒）；`0` 表示旧记录未知。
    #[serde(default)]
    pub created_at_epoch_secs: u64,
    /// 最后更新时间（Unix epoch 秒）；`0` 表示旧记录未知。
    #[serde(default)]
    pub updated_at_epoch_secs: u64,
}

/// 一条 remote 快照：登记 / 同步时看到的名称与 URL。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRecord {
    /// remote 名称，如 `origin`。
    pub name: String,
    /// `git remote get-url --push` 的原始值；比较时忽略首尾空白与末尾 `/`、`.git`。
    pub url: String,
    /// `git remote get-url` 的原始值；与 `url` 相同时记 `None`（不必重复保存）。
    ///
    /// 旧配置没有这个字段，读取时为 `None`，表示「不知道 fetch URL 是否不同」，
    /// 调用方不能据此推断两者一致。
    #[serde(default)]
    pub fetch_url: Option<String>,
}

/// `pre-push` Hook 的安装状态。
///
/// 未知或无法判断的情况用 [`HookStatus::Unknown`] 表示，不要猜测成 `Healthy`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HookStatus {
    /// Hook 已安装，版本标记与内容校验都通过（由 GitGuard 生成且为当前版本）。
    Healthy,
    /// Hook 由 GitGuard 安装，但版本落后或缺少版本标记，需要重新安装升级。
    Outdated,
    /// 仓库里没有安装 Hook。
    Missing,
    /// Hook 存在但内容被修改过（含保留标记行却删改了 GitGuard 调用行的篡改）。
    Modified,
    /// Hook 存在但与用户的其它 Hook 管理器冲突。
    Conflict,
    /// 尚未检查，或检查过程中无法判断。
    #[default]
    Unknown,
}

impl Default for AppConfig {
    /// 首次运行时的默认配置：一个空的仓库列表加默认全局设置。
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            global: GlobalConfig::default(),
            repositories: Vec::new(),
            identities: Vec::new(),
        }
    }
}

impl Default for GlobalConfig {
    /// 未登记的仓库默认不拦截；超时 180 秒；紧急禁用默认关闭。
    fn default() -> Self {
        Self {
            require_confirmation_for_unregistered_repositories: false,
            confirmation_timeout_seconds: 180,
            emergency_push_disabled: false,
            denied_identity_ids: Vec::new(),
            default_identity_id: None,
        }
    }
}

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

/// 按规范路径查找仓库配置（只读）。
pub fn find_repo<'a>(config: &'a AppConfig, canonical_path: &str) -> Option<&'a RepoConfig> {
    config
        .repositories
        .iter()
        .find(|repo| repo.canonical_path == canonical_path)
}

/// 按规范路径查找仓库配置（可修改），用于更新 Hook 状态等字段。
pub fn find_repo_mut<'a>(
    config: &'a mut AppConfig,
    canonical_path: &str,
) -> Option<&'a mut RepoConfig> {
    config
        .repositories
        .iter_mut()
        .find(|repo| repo.canonical_path == canonical_path)
}

/// 登记或更新一个仓库，并返回它的最新配置。
///
/// - 已登记：只更新 `push_confirmation_enabled`，保留原有 `repository_id`、规则与 Hook 状态；
/// - 未登记：按传入的 `repository_id` 新建一条记录，Hook 状态记为 [`HookStatus::Unknown`]。
///
/// `repository_id` 会同时写进 Hook 脚本，CLI 靠它把 Hook 与这条记录对应起来。
/// 已登记的仓库必须由调用方传入原有 id，否则重写出来的 Hook 会带着一个配置里不存在的
/// id，CLI 会按「记录丢失」处理（仍要求确认，不会静默放行）。
///
/// 调用方修改完返回值后，需要再调用 [`save_config`] 才会落到磁盘。
pub fn add_or_update_repo(
    config: &mut AppConfig,
    canonical_path: String,
    repository_id: String,
    enabled: bool,
) -> &mut RepoConfig {
    let existing = config
        .repositories
        .iter()
        .position(|repo| repo.canonical_path == canonical_path);

    let index = match existing {
        Some(index) => {
            // 已登记过：沿用原记录，避免同一路径出现重复条目。
            config.repositories[index].push_confirmation_enabled = enabled;
            index
        }
        None => {
            config.repositories.push(RepoConfig {
                repository_id,
                canonical_path,
                push_confirmation_enabled: enabled,
                ..RepoConfig::default()
            });
            // 刚 push 进去的元素一定在最后一位。
            config.repositories.len() - 1
        }
    };

    &mut config.repositories[index]
}

/// 按 id / 规范路径解析仓库登记记录的结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RepositoryMatch<'a> {
    /// 命中登记记录（按 id 优先，其次按路径）。
    Found(&'a RepoConfig),
    /// Hook 带了仓库 id，但配置里找不到对应记录：开关不可知，调用方必须按
    /// 「需要确认」处理，不能静默放行。
    RecordMissing,
    /// 不带 id 的旧脚本 / 手动调用，且路径也未登记：回落到全局默认。
    Unregistered,
}

/// 解析当前仓库对应的登记记录。
///
/// 顺序：带 id 先按 id 查（目录改名 / 移动后仍能找到原记录）；
/// 不带 id 时按规范路径查；都查不到才是未登记。
pub fn resolve_repository<'a>(
    config: &'a AppConfig,
    canonical_path: &str,
    repository_id: Option<&str>,
) -> RepositoryMatch<'a> {
    if let Some(repository_id) = repository_id {
        return match config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        {
            Some(repo) => RepositoryMatch::Found(repo),
            None => RepositoryMatch::RecordMissing,
        };
    }

    match find_repo(config, canonical_path) {
        Some(repo) => RepositoryMatch::Found(repo),
        None => RepositoryMatch::Unregistered,
    }
}

/// 邮箱归一化：去首尾空白并转小写；用于身份登记与 committer email 匹配。
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// 校验展示名：可空；非空时长度受限、无控制字符。
pub fn validate_label(label: &str) -> Result<()> {
    if label.len() > 120 || label.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(
            "identity label must be at most 120 characters without control characters".into(),
        ));
    }
    Ok(())
}

/// 判断邮箱形状是否合法；先归一化再做形状检查，不验证邮箱真实存在。
///
/// 这是 `user.email` 的**唯一**形状口径：登记侧的 [`validate_identity`] 与
/// CLI 侧的提交身份判定都复用它，避免「登记的邮箱很严、读到的邮箱很松」
/// 让一条形状非法的提交绕过 fail-closed 档位。
pub fn is_valid_email(email: &str) -> bool {
    let email = normalize_email(email);
    !email.is_empty()
        && email.len() <= 254
        && !email.chars().any(|c| c.is_control() || c.is_whitespace())
        && email.contains('@')
        && !email.starts_with('@')
        && !email.ends_with('@')
}

/// 校验提交身份字段；只做形状检查，不验证邮箱真实存在。
pub fn validate_identity(name: &str, email: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(
            "identity name must be 1-120 characters without control characters".into(),
        ));
    }
    if !is_valid_email(email) {
        return Err(GitGuardError::InvalidInput(
            "identity email is not a plausible user.email value".into(),
        ));
    }
    Ok(())
}

/// 新增或更新一条提交身份；按 `identity_id` 命中已有记录。
///
/// 同一邮箱允许属于多个身份（不强绑唯一）；更新时保留原 `created_at`，
/// `updated_at` 由调用方传入（本层不读时间）。
/// 返回最终的记录；调用方修改完其它字段后需要再 [`save_config`] 落盘。
pub fn add_or_update_identity(
    config: &mut AppConfig,
    identity_id: String,
    label: String,
    name: String,
    email: String,
    now_epoch_secs: u64,
) -> &mut IdentityConfig {
    let existing = config
        .identities
        .iter()
        .position(|identity| identity.identity_id == identity_id);

    let index = match existing {
        Some(index) => {
            let identity = &mut config.identities[index];
            identity.label = label;
            identity.name = name;
            identity.email = email;
            identity.updated_at_epoch_secs = now_epoch_secs;
            index
        }
        None => {
            config.identities.push(IdentityConfig {
                identity_id,
                label,
                name,
                email,
                status: IdentityStatus::Active,
                created_at_epoch_secs: now_epoch_secs,
                updated_at_epoch_secs: now_epoch_secs,
            });
            config.identities.len() - 1
        }
    };

    &mut config.identities[index]
}

/// 按 id 查找已登记身份。
pub fn find_identity<'a>(config: &'a AppConfig, identity_id: &str) -> Option<&'a IdentityConfig> {
    config
        .identities
        .iter()
        .find(|identity| identity.identity_id == identity_id)
}

/// 设置（或清空）全局默认提交身份。
///
/// 只接受已登记且处于 [`IdentityStatus::Active`] 的身份；`None` 表示取消默认。
/// 本操作不改写任何仓库的绑定与 Git 配置，只影响继承模式的仓库的生效身份。
pub fn set_default_identity(config: &mut AppConfig, identity_id: Option<&str>) -> Result<()> {
    if let Some(identity_id) = identity_id {
        let identity = find_identity(config, identity_id).ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown identity id {identity_id}"))
        })?;
        if identity.status != IdentityStatus::Active {
            return Err(GitGuardError::InvalidInput(format!(
                "identity {identity_id} is disabled and cannot be the default"
            )));
        }
    }
    config.global.default_identity_id = identity_id.map(str::to_string);
    Ok(())
}

/// 启用 / 停用一条提交身份。
///
/// 停用默认身份时拒绝（需先指定新的默认身份或取消默认），
/// 避免继承模式的仓库静默落到一个停用身份上。
pub fn set_identity_status(
    config: &mut AppConfig,
    identity_id: &str,
    status: IdentityStatus,
) -> Result<()> {
    let is_default = config.global.default_identity_id.as_deref() == Some(identity_id);
    if status == IdentityStatus::Disabled && is_default {
        return Err(GitGuardError::InvalidInput(
            "the default identity cannot be disabled; choose a new default first".into(),
        ));
    }
    let identity = config
        .identities
        .iter_mut()
        .find(|identity| identity.identity_id == identity_id)
        .ok_or_else(|| GitGuardError::InvalidInput(format!("unknown identity id {identity_id}")))?;
    identity.status = status;
    Ok(())
}

/// 显式绑定（`BindingMode::Explicit`）引用了该身份的仓库列表。
///
/// 用于编辑 / 删除前展示影响范围；继承模式的仓库不算引用，
/// 因为它们只跟随全局默认身份，不指向具体身份记录。
pub fn referencing_repositories<'a>(
    config: &'a AppConfig,
    identity_id: &str,
) -> Vec<&'a RepoConfig> {
    config
        .repositories
        .iter()
        .filter(|repo| {
            repo.binding_mode == BindingMode::Explicit
                && repo.bound_identity_id.as_deref() == Some(identity_id)
        })
        .collect()
}

/// 删除一条提交身份。
///
/// 规则（对应设计 5.3）：
/// - 被任何仓库显式引用时拒绝，除非给出已登记的 `replacement` 批量换绑；
/// - 是全局默认身份时拒绝，除非 `replacement` 接替默认；传 `None` 且调用方
///   已先行取消默认则正常删除；
/// - 删除时级联清掉指向它的继承模式参考绑定与禁止项，不留悬空引用；
/// - 保护开关、分支规则等其它字段不受影响。
pub fn remove_identity(
    config: &mut AppConfig,
    identity_id: &str,
    replacement: Option<&str>,
) -> Result<()> {
    if !config
        .identities
        .iter()
        .any(|identity| identity.identity_id == identity_id)
    {
        return Err(GitGuardError::InvalidInput(format!(
            "unknown identity id {identity_id}"
        )));
    }
    if let Some(replacement) = replacement {
        if replacement == identity_id {
            return Err(GitGuardError::InvalidInput(
                "replacement identity must differ from the identity being removed".into(),
            ));
        }
        match find_identity(config, replacement) {
            None => {
                return Err(GitGuardError::InvalidInput(format!(
                    "unknown replacement identity id {replacement}"
                )));
            }
            Some(identity) if identity.status != IdentityStatus::Active => {
                return Err(GitGuardError::InvalidInput(format!(
                    "replacement identity {replacement} is disabled and cannot take over bindings"
                )));
            }
            Some(_) => {}
        }
    }

    let referenced = config.repositories.iter().any(|repo| {
        repo.binding_mode == BindingMode::Explicit
            && repo.bound_identity_id.as_deref() == Some(identity_id)
    });
    if referenced && replacement.is_none() {
        return Err(GitGuardError::InvalidInput(format!(
            "identity {identity_id} is still bound by repositories"
        )));
    }
    if config.global.default_identity_id.as_deref() == Some(identity_id) && replacement.is_none() {
        return Err(GitGuardError::InvalidInput(
            "the default identity cannot be removed; choose a new default first".into(),
        ));
    }

    if let Some(replacement) = replacement {
        for repo in &mut config.repositories {
            if repo.bound_identity_id.as_deref() == Some(identity_id) {
                repo.bound_identity_id = Some(replacement.to_string());
            }
        }
        if config.global.default_identity_id.as_deref() == Some(identity_id) {
            config.global.default_identity_id = Some(replacement.to_string());
        }
        for denied in &mut config.global.denied_identity_ids {
            if denied == identity_id {
                *denied = replacement.to_string();
            }
        }
    }

    config
        .identities
        .retain(|identity| identity.identity_id != identity_id);
    for repo in &mut config.repositories {
        if repo.bound_identity_id.as_deref() == Some(identity_id) {
            repo.bound_identity_id = None;
        }
    }
    config
        .global
        .denied_identity_ids
        .retain(|denied| denied != identity_id);
    if config.global.default_identity_id.as_deref() == Some(identity_id) {
        config.global.default_identity_id = None;
    }
    Ok(())
}

/// 按 committer email 查找已登记身份（归一化后精确匹配）。
///
/// 这一条路径只看邮箱，不看 [`IdentityStatus`]：已停用身份仍然会被策略层当成
/// 「已登记」。本轮不改变策略语义，停用只影响展示与新的绑定；测试里固化了这个现状。
pub fn find_identity_by_email<'a>(
    config: &'a AppConfig,
    email: &str,
) -> Option<&'a IdentityConfig> {
    let normalized = normalize_email(email);
    if normalized.is_empty() {
        return None;
    }
    config
        .identities
        .iter()
        .find(|identity| normalize_email(&identity.email) == normalized)
}

/// 为仓库设置身份绑定（模式 + 目标身份）。
///
/// 绑定只影响策略匹配与展示，不构成远端认证，也不修改任何 Git 配置。
/// - [`BindingMode::Explicit`]：`identity_id` 必须是已登记且启用的身份，
///   否则拒绝（避免悬空或停用引用）；
/// - [`BindingMode::Inherit`]：清空显式绑定，回到跟随全局默认。
pub fn set_repo_binding(
    config: &mut AppConfig,
    repository_id: &str,
    mode: BindingMode,
    identity_id: Option<&str>,
) -> Result<()> {
    // 显式绑定的目标身份必须存在且启用；先完成只读校验再写入，避免读写借用冲突。
    let explicit_target: Option<&str> = match mode {
        BindingMode::Explicit => {
            let target = identity_id.ok_or_else(|| {
                GitGuardError::InvalidInput("explicit binding requires an identity id".into())
            })?;
            let identity = find_identity(config, target).ok_or_else(|| {
                GitGuardError::InvalidInput(format!("unknown identity id {target}"))
            })?;
            if identity.status != IdentityStatus::Active {
                return Err(GitGuardError::InvalidInput(format!(
                    "identity {target} is disabled and cannot be bound"
                )));
            }
            Some(target)
        }
        BindingMode::Inherit => None,
    };
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    match (mode, explicit_target) {
        (BindingMode::Explicit, Some(target)) => {
            repo.binding_mode = BindingMode::Explicit;
            repo.bound_identity_id = Some(target.to_string());
        }
        _ => {
            repo.binding_mode = BindingMode::Inherit;
            repo.bound_identity_id = None;
        }
    }
    Ok(())
}

/// 解析仓库当前「生效身份」的预期定义。
///
/// 返回 `(身份, 是否因绑定/默认指向而失效)`：
/// - 显式绑定：指向被删除或停用的身份时 `BindingBroken` 方向（第二个返回值为 `true`）；
///   指向正常身份时返回该身份；
/// - 继承模式：有默认身份且启用时返回它；有默认但已停用/悬空时
///   同样按失效报（`true`）；没有默认身份时返回 `None, false`（即「未绑定」）。
pub fn effective_identity<'a>(
    config: &'a AppConfig,
    repo: &'a RepoConfig,
) -> (Option<&'a IdentityConfig>, bool) {
    let target_id = match repo.binding_mode {
        BindingMode::Explicit => repo.bound_identity_id.as_deref(),
        BindingMode::Inherit => config.global.default_identity_id.as_deref(),
    };
    let Some(target_id) = target_id else {
        return (None, false);
    };
    match find_identity(config, target_id) {
        Some(identity) if identity.status == IdentityStatus::Active => (Some(identity), false),
        Some(_) => (None, true),
        None => (None, true),
    }
}

/// 身份配置的形状化状态：只描述「配置层预期与 Git 实际是否对得上」。
///
/// 这是诊断用的派生状态，不进入策略链，也不能被用来推断一次推送能不能放行。
/// 绑定模式（继承 / 显式）由 [`RepoConfig::binding_mode`] 单独展示，
/// 不在这个状态里重复表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityConfigStatus {
    /// 没有任何生效身份（继承模式下未设全局默认，或显式绑定被清空）。
    Unbound,
    /// 绑定指向的身份已被删除或停用：禁止静默回落，必须让用户看到。
    BindingBroken,
    /// Git 实际生效的 `user.name` / `user.email` 与配置层预期不一致。
    GitConfigMismatch,
    /// 无法判断（Git 配置读取失败或预期身份缺少可比对的字段）。fail-closed 方向，绝不返回「正常」。
    Indeterminate,
    /// 配置层预期与 Git 实际一致。
    Aligned,
}

impl IdentityConfigStatus {
    /// 稳定的字符串形式：界面与命令只依赖这些字符串，文案可变。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unbound => "unbound",
            Self::BindingBroken => "binding_broken",
            Self::GitConfigMismatch => "git_config_mismatch",
            Self::Indeterminate => "indeterminate",
            Self::Aligned => "aligned",
        }
    }
}

/// 比较配置层的预期身份与 Git 实际生效的 `user.name` / `user.email`。
///
/// `actual` 为 `None` 表示 Git 配置读取失败，归入 [`IdentityConfigStatus::Indeterminate`]；
/// 读成功但 Git 里没有配齐（空字符串）属于「预期与实际不符」，要提醒用户去修，
/// 而不是当成「无法判断」。本函数不执行 Git，读取由调用方（`gitguard-git`）完成。
/// 比较按首尾空白剔除、邮箱大小写不敏感。
pub fn check_identity_config(
    config: &AppConfig,
    repo: &RepoConfig,
    actual: Option<(&str, &str)>,
) -> IdentityConfigStatus {
    let (identity, broken) = effective_identity(config, repo);
    if broken {
        return IdentityConfigStatus::BindingBroken;
    }
    let Some(identity) = identity else {
        return IdentityConfigStatus::Unbound;
    };
    if identity.name.trim().is_empty() || identity.email.trim().is_empty() {
        // 登记记录形状异常（旧数据或被改过的配置）：不猜，按无法判断报。
        return IdentityConfigStatus::Indeterminate;
    }
    let Some((actual_name, actual_email)) = actual else {
        return IdentityConfigStatus::Indeterminate;
    };
    if identity.name.trim() == actual_name.trim()
        && normalize_email(&identity.email) == normalize_email(actual_email)
    {
        IdentityConfigStatus::Aligned
    } else {
        IdentityConfigStatus::GitConfigMismatch
    }
}

/// 校验分支规则模式：非空、长度受限、无空白 / 控制字符 / 花括号 / 反斜杠。
///
/// 这是写入边界的形状校验，字符集与策略层 `gitguard_policy::validate_branch_pattern`
/// 保持一致（两处都有回归测试兜住漂移）。
fn validate_branch_pattern(pattern: &str) -> Result<()> {
    if pattern.is_empty() || pattern.len() > 200 {
        return Err(GitGuardError::InvalidInput(
            "branch pattern must be non-empty and at most 200 bytes".into(),
        ));
    }
    if pattern
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '{' | '}' | '\\'))
    {
        return Err(GitGuardError::InvalidInput(
            "branch pattern contains forbidden characters".into(),
        ));
    }
    Ok(())
}

/// 整体替换某个仓库的分支规则。
///
/// 每条规则写入前先校验模式；决策只接受 allow / deny / confirm 三种显式取值（由
/// [`Decision`] 保证）。本层不判断优先级，那由策略层在读取时结算。
pub fn set_branch_rules(
    config: &mut AppConfig,
    repository_id: &str,
    rules: Vec<BranchRuleConfig>,
) -> Result<()> {
    for rule in &rules {
        validate_branch_pattern(&rule.pattern)?;
    }
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    repo.branch_rules = rules;
    Ok(())
}

/// 用 `git remote` 的实际列表刷新仓库的 remote 快照。
///
/// 本层不执行 Git：名称与 URL 由调用方（桌面端 / CLI）提供，这里只负责
/// 写入前的基本形状校验（名称非空、无空白与控制字符）并整体替换旧快照。
pub fn set_remote_snapshot(
    config: &mut AppConfig,
    repository_id: &str,
    remotes: Vec<RemoteRecord>,
) -> Result<()> {
    for remote in &remotes {
        if remote.name.is_empty()
            || remote.name.len() > 120
            || remote
                .name
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(GitGuardError::InvalidInput(format!(
                "remote name '{}' is not usable",
                gitguard_audit_sanitize_hint(&remote.name)
            )));
        }
        if remote.url.len() > 2048 || remote.url.chars().any(char::is_control) {
            return Err(GitGuardError::InvalidInput(
                "remote url is too long or contains control characters".into(),
            ));
        }
        if let Some(fetch_url) = &remote.fetch_url {
            if fetch_url.len() > 2048 || fetch_url.chars().any(char::is_control) {
                return Err(GitGuardError::InvalidInput(
                    "remote fetch url is too long or contains control characters".into(),
                ));
            }
        }
    }
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    repo.remotes = remotes;
    Ok(())
}

/// 错误信息里不直接回显外部输入，只给长度提示。
fn gitguard_audit_sanitize_hint(value: &str) -> String {
    format!("<{} bytes>", value.len())
}

/// 比较两个 remote URL 是否指向同一地址：忽略首尾空白、末尾 `/` 与 `.git` 后缀，
/// 并对 **scheme 与 host** 做大小写归一（DNS 名与 scheme 本身不区分大小写）。
///
/// path（含仓库名）与 userinfo（凭据里的用户名）**保持大小写敏感**：
/// 区分大小写的服务端能把 `Team/Repo` 与 `team/repo` 判成「改了地址」，
/// 这是 fail-closed 方向；反过来把它们小写归一会让真实变更被当成一致。
pub fn remote_urls_match(left: &str, right: &str) -> bool {
    fn normalize(url: &str) -> String {
        let value = url.trim().trim_end_matches('/');
        let mut out = match value.find("://") {
            Some(index) => {
                let (scheme, rest) = value.split_at(index);
                let rest = &rest[3..];
                let authority_end = rest.find('/').unwrap_or(rest.len());
                let (authority, tail) = rest.split_at(authority_end);
                let host_start = authority.rfind('@').map(|at| at + 1).unwrap_or(0);
                let (userinfo, host) = authority.split_at(host_start);
                let mut built = scheme.to_ascii_lowercase();
                built.push_str("://");
                built.push_str(userinfo);
                built.push_str(&host.to_ascii_lowercase());
                built.push_str(tail);
                built
            }
            // 没有 `://`：scp 形式 `user@host:path` 只归一 host；其余（本地路径）原样比较。
            None => match scp_like_host_end(value) {
                Some((host_start, host_end)) => {
                    let (head, rest) = value.split_at(host_start);
                    let (host, tail) = rest.split_at(host_end - host_start);
                    let mut built = head.to_string();
                    built.push_str(&host.to_ascii_lowercase());
                    built.push_str(tail);
                    built
                }
                None => value.to_string(),
            },
        };
        if out.ends_with(".git") {
            out.truncate(out.len() - 4);
        }
        out
    }

    /// 找出 scp 形式里 host 的范围（`user@` 之后、`:` 之前）；不是这种形式时返回 `None`。
    fn scp_like_host_end(url: &str) -> Option<(usize, usize)> {
        let at = url.find('@')?;
        let colon = url[at..].find(':')?;
        let host_start = at + 1;
        let host_end = at + colon;
        // host 里不能带 `/`（否则是本地路径里的 `@`），也不能为空。
        if host_start >= host_end || url[host_start..host_end].contains('/') {
            return None;
        }
        Some((host_start, host_end))
    }

    !left.trim().is_empty() && !right.trim().is_empty() && normalize(left) == normalize(right)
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

    Ok(config)
}

/// 把配置写到指定文件，供默认位置、桌面端与测试共用。
pub fn save_config_to(config: &AppConfig, path: &Path) -> Result<()> {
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

    // 临时文件必须和正式文件在同一分区，rename 才能是原子替换。
    let temp_path = dir.join(TEMP_FILE_NAME);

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
mod tests {
    use super::*;
    use uuid::Uuid;

    /// 生成一个新的仓库 id；真实调用方由桌面端生成，测试里同样只关心形状。
    fn new_id() -> String {
        Uuid::new_v4().to_string()
    }

    /// 在临时目录里拼出与真实配置同名的文件路径。
    /// 测试绝不触碰用户真实的配置目录。
    fn temp_config_path(dir: &Path) -> PathBuf {
        dir.join(CONFIG_FILE_NAME)
    }

    fn tempdir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temporary directory should be created")
    }

    #[test]
    fn default_config_has_expected_values() {
        let config = AppConfig::default();
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        // 未登记的仓库默认不受保护：默认拦截会让刚装好的工具立刻卡住所有 push。
        assert!(
            !config
                .global
                .require_confirmation_for_unregistered_repositories
        );
        assert_eq!(config.global.confirmation_timeout_seconds, 180);
        assert!(config.repositories.is_empty());
    }

    #[test]
    fn legacy_default_push_confirmation_key_is_still_readable() {
        // 字段改名前写出的配置仍含 `default_push_confirmation`；读不出来会让
        // 升级后的每一次 push 都因「配置无法解析」被拒绝。
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        fs::write(
            &path,
            br#"{"schema_version":1,"global":{"default_push_confirmation":true,"confirmation_timeout_seconds":90},"repositories":[]}"#,
        )
        .expect("write legacy config");

        let config = load_config_from(&path).expect("legacy config should load");
        assert!(
            config
                .global
                .require_confirmation_for_unregistered_repositories
        );
        assert_eq!(config.global.confirmation_timeout_seconds, 90);

        // 重新保存后应写成新键，旧键不再出现。
        save_config_to(&config, &path).expect("save config");
        let saved = fs::read_to_string(&path).expect("read saved config");
        assert!(saved.contains("require_confirmation_for_unregistered_repositories"));
        assert!(!saved.contains("default_push_confirmation"));
    }

    #[test]
    fn hooks_status_serializes_as_plain_strings() {
        // JSON 里必须是可读的字符串，方便人工排查配置文件。
        let json = serde_json::to_string(&HookStatus::Modified).expect("status should serialize");
        assert_eq!(json, "\"Modified\"");
        let restored: HookStatus =
            serde_json::from_str(&json).expect("status should deserialize back");
        assert_eq!(restored, HookStatus::Modified);
    }

    #[test]
    fn config_round_trips_through_json() {
        let mut config = AppConfig {
            global: GlobalConfig {
                confirmation_timeout_seconds: 60,
                ..GlobalConfig::default()
            },
            ..AppConfig::default()
        };
        add_or_update_repo(&mut config, "/Users/dev/project".into(), new_id(), false);

        let json = serde_json::to_string(&config).expect("config should serialize");
        let restored: AppConfig = serde_json::from_str(&json).expect("json should deserialize");

        assert_eq!(restored, config);
    }

    #[test]
    fn find_repo_locates_by_canonical_path() {
        let mut config = AppConfig::default();
        add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);
        add_or_update_repo(&mut config, "/repos/b".into(), new_id(), false);

        assert!(find_repo(&config, "/repos/a").is_some());
        assert_eq!(
            find_repo(&config, "/repos/b").map(|repo| repo.push_confirmation_enabled),
            Some(false)
        );
        assert!(find_repo(&config, "/repos/missing").is_none());
    }

    #[test]
    fn find_repo_mut_updates_in_place() {
        let mut config = AppConfig::default();
        add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);

        let repo = find_repo_mut(&mut config, "/repos/a").expect("repo should exist");
        repo.hook_status = HookStatus::Healthy;
        repo.push_confirmation_enabled = false;

        let stored = find_repo(&config, "/repos/a").expect("repo should still exist");
        assert_eq!(stored.hook_status, HookStatus::Healthy);
        assert!(!stored.push_confirmation_enabled);
        assert!(find_repo_mut(&mut config, "/repos/missing").is_none());
    }

    #[test]
    fn add_or_update_repo_creates_then_updates() {
        let mut config = AppConfig::default();
        let created_id = new_id();

        let created = add_or_update_repo(&mut config, "/repos/a".into(), created_id.clone(), true);
        assert_eq!(created.repository_id, created_id, "新记录应使用传入的 id");
        assert_eq!(config.repositories.len(), 1);
        assert_eq!(config.repositories[0].hook_status, HookStatus::Unknown);

        // 更新时即使传了另一个 id，也必须沿用已登记的那一个，否则 Hook 里的标记会失配。
        let updated = add_or_update_repo(&mut config, "/repos/a".into(), new_id(), false);
        assert_eq!(updated.repository_id, created_id, "更新时 ID 必须保持不变");
        assert!(!updated.push_confirmation_enabled);
        assert_eq!(config.repositories.len(), 1, "同一路径不能重复登记");
    }

    #[test]
    fn registered_repo_follows_its_own_switch_only() {
        let mut config = AppConfig::default(); // 未登记仓库默认不拦截
        let off_id = new_id();
        add_or_update_repo(&mut config, "/repos/off".into(), off_id.clone(), false);

        // 带 id 命中登记记录：只看该记录自己的开关。
        let matched = resolve_repository(&config, "/repos/off", Some(&off_id));
        assert!(matches!(matched, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));
        // 旧版脚本不带 id，仍按规范路径查记录。
        let by_path = resolve_repository(&config, "/repos/off", None);
        assert!(matches!(by_path, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));
        assert_eq!(
            resolve_repository(&config, "/repos/unregistered", None),
            RepositoryMatch::Unregistered,
            "未登记的仓库应回落到全局默认（默认 false）"
        );

        config
            .global
            .require_confirmation_for_unregistered_repositories = true;
        assert_eq!(
            resolve_repository(&config, "/repos/unregistered", None),
            RepositoryMatch::Unregistered
        );
        // 全局开关不得改写已登记仓库的开关。
        let by_path = resolve_repository(&config, "/repos/off", None);
        assert!(matches!(by_path, RepositoryMatch::Found(repo) if !repo.push_confirmation_enabled));

        let on_id = new_id();
        add_or_update_repo(&mut config, "/repos/on".into(), on_id.clone(), true);
        let matched = resolve_repository(&config, "/repos/on", Some(&on_id));
        assert!(matches!(matched, RepositoryMatch::Found(repo) if repo.push_confirmation_enabled));
    }

    #[test]
    fn repository_id_lookup_survives_a_moved_repository() {
        let mut config = AppConfig::default();
        let id = new_id();
        add_or_update_repo(&mut config, "/repos/old-path".into(), id.clone(), true);

        // 目录改名或移动后路径不再匹配，但 Hook 里的 id 仍能找到原记录。
        let matched = resolve_repository(&config, "/repos/new-path", Some(&id));
        assert!(matches!(matched, RepositoryMatch::Found(repo) if repo.push_confirmation_enabled));
    }

    #[test]
    fn a_repository_id_without_a_record_must_not_fall_back_to_allow() {
        // 回归：配置文件被删除或回滚后 Hook 仍在。带 id 的脚本必须按「记录丢失」
        // 处理（调用方要求确认），不能因为「查不到记录」就静默放行。
        let config = AppConfig::default();
        let id = new_id();

        assert_eq!(
            resolve_repository(&config, "/repos/a", Some(&id)),
            RepositoryMatch::RecordMissing
        );
        // 对照：旧版脚本没有 id 时只能回落到全局开关（默认关闭）。
        assert_eq!(
            resolve_repository(&config, "/repos/a", None),
            RepositoryMatch::Unregistered
        );
    }

    #[test]
    fn config_file_path_lives_in_config_dir() {
        let dir = config_dir().expect("platform config dir should be resolvable");
        let file = config_file_path().expect("config file path should be resolvable");

        assert!(file.is_absolute());
        assert_eq!(Some(dir.as_path()), file.parent());
        assert_eq!(
            file.file_name().and_then(|name| name.to_str()),
            Some(CONFIG_FILE_NAME)
        );

        let expected_dir_name = if cfg!(target_os = "macos") {
            "dev.gitguard.desktop"
        } else {
            "gitguard"
        };
        assert_eq!(
            dir.file_name().and_then(|name| name.to_str()),
            Some(expected_dir_name)
        );
    }

    #[test]
    fn load_config_returns_default_when_file_is_missing() {
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        assert!(!path.exists(), "测试前提：文件不存在");

        let config = load_config_from(&path).expect("缺失文件应回落到默认配置");
        assert_eq!(config, AppConfig::default());
        assert!(!path.exists(), "加载缺失文件不得创建文件");
    }

    #[test]
    fn save_config_then_load_config_round_trips() {
        let dir = tempdir();
        let path = temp_config_path(dir.path());

        let mut config = AppConfig {
            global: GlobalConfig {
                confirmation_timeout_seconds: 42,
                ..GlobalConfig::default()
            },
            ..AppConfig::default()
        };
        add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);

        save_config_to(&config, &path).expect("保存应成功");
        assert!(path.exists(), "正式文件应已写入");

        let loaded = load_config_from(&path).expect("刚保存的配置应能加载");
        assert_eq!(loaded, config);
    }

    #[test]
    fn save_config_is_atomic_and_leaves_no_temporary_file() {
        let dir = tempdir();
        let path = temp_config_path(dir.path());

        save_config_to(&AppConfig::default(), &path).expect("第一次保存应成功");
        // 第二次保存会覆盖已存在的文件，同样不能留下临时文件。
        save_config_to(&AppConfig::default(), &path).expect("覆盖保存应成功");

        assert!(
            !dir.path().join(TEMP_FILE_NAME).exists(),
            "rename 之后临时文件必须消失"
        );

        let mut names: Vec<String> = fs::read_dir(dir.path())
            .expect("应能列出临时目录")
            .map(|entry| {
                entry
                    .expect("目录项应可读取")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(names, vec![CONFIG_FILE_NAME.to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn saved_config_is_private_to_the_current_user() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir();
        let path = temp_config_path(dir.path());

        save_config_to(&AppConfig::default(), &path).expect("保存应成功");
        // 第二次保存会覆盖已存在的文件（rename 不继承旧权限），同样必须是 0600。
        save_config_to(&AppConfig::default(), &path).expect("覆盖保存应成功");

        let mode = fs::metadata(&path)
            .expect("stat config")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "配置里的 remote 快照可能内嵌凭据，必须只对当前用户可读写"
        );
    }

    #[test]
    fn save_config_creates_missing_directory() {
        let dir = tempdir();
        // 使用两层尚不存在的子目录，验证 create_dir_all 的行为。
        let path = dir
            .path()
            .join("nested")
            .join("config")
            .join(CONFIG_FILE_NAME);

        save_config_to(&AppConfig::default(), &path).expect("应自动创建目录并保存");
        assert!(path.exists());
    }

    #[test]
    fn malformed_config_file_is_rejected() {
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        fs::write(&path, b"{ this is not json }").expect("应能写入测试文件");

        assert!(
            matches!(load_config_from(&path), Err(GitGuardError::InvalidInput(_))),
            "损坏的 JSON 必须报 InvalidInput，不能用默认值静默覆盖"
        );
    }

    #[test]
    fn unsupported_schema_version_is_rejected() {
        let dir = tempdir();
        let path = temp_config_path(dir.path());

        let config = AppConfig {
            schema_version: SCHEMA_VERSION + 1,
            ..AppConfig::default()
        };
        save_config_to(&config, &path).expect("保存应成功");

        assert!(
            matches!(load_config_from(&path), Err(GitGuardError::InvalidInput(_))),
            "版本不认识时应报 InvalidInput"
        );
    }

    #[test]
    fn identity_email_normalization_and_validation() {
        assert_eq!(normalize_email("  Ada@Example.COM "), "ada@example.com");
        assert!(validate_identity("Ada", "ada@example.com").is_ok());
        // 名字为空或带控制字符、邮箱缺 `@` 或以 `@` 开头/结尾都不合法。
        assert!(validate_identity("", "ada@example.com").is_err());
        assert!(validate_identity("Ada\u{1}", "ada@example.com").is_err());
        assert!(validate_identity("Ada", "adaexample.com").is_err());
        assert!(validate_identity("Ada", "@example.com").is_err());
        assert!(validate_identity("Ada", "ada@").is_err());

        // 形状口径是登记侧与 CLI 侧共用的唯一入口：两边必须对同一条邮箱给出相同结论，
        // 否则「非法邮箱→Unbound→被开关放过去」会绕过 fail-closed。
        assert!(is_valid_email(" ada@example.com "));
        assert!(!is_valid_email("adaexample.com"));
        assert!(!is_valid_email("@example.com"));
        assert!(!is_valid_email("ada@"));
        assert!(!is_valid_email(""));
        assert!(!is_valid_email("ada\u{1}@example.com"));
        assert!(!is_valid_email("ada b@example.com"));
        assert!(!is_valid_email(&format!("{}@example.com", "a".repeat(250))));
        for rejected in [
            "adaexample.com",
            "@example.com",
            "ada@",
            "ada\u{1}@example.com",
            "ada b@example.com",
        ] {
            assert!(
                validate_identity("Ada", rejected).is_err(),
                "非法邮箱 {rejected:?} 应被登记侧拦下"
            );
            assert!(
                !is_valid_email(rejected),
                "非法邮箱 {rejected:?} 形状应不合法"
            );
        }
    }

    #[test]
    fn add_or_update_identity_keys_by_id_and_allows_shared_emails() {
        let mut config = AppConfig::default();
        let id = new_id();
        add_or_update_identity(
            &mut config,
            id.clone(),
            "个人".into(),
            "Ada".into(),
            "Ada@Example.com".into(),
            100,
        );
        assert_eq!(config.identities.len(), 1);
        assert_eq!(config.identities[0].created_at_epoch_secs, 100);

        // 同 id 再次写入是更新：保留 created_at，刷新 updated_at。
        add_or_update_identity(
            &mut config,
            id.clone(),
            "工作".into(),
            "Ada L".into(),
            "ada@example.com".into(),
            200,
        );
        assert_eq!(config.identities.len(), 1);
        assert_eq!(config.identities[0].label, "工作");
        assert_eq!(config.identities[0].created_at_epoch_secs, 100);
        assert_eq!(config.identities[0].updated_at_epoch_secs, 200);

        // 同一邮箱可以属于另一个身份：不强绑唯一。
        let other = new_id();
        add_or_update_identity(
            &mut config,
            other.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            300,
        );
        assert_eq!(config.identities.len(), 2);

        let found = find_identity_by_email(&config, "  ADA@example.com ");
        assert!(found.is_some(), "归一化邮箱仍可用于策略匹配");
        assert!(find_identity(&config, &id).is_some());
        assert!(find_identity(&config, "ghost").is_none());
        assert!(find_identity_by_email(&config, "nobody@example.com").is_none());
        assert!(find_identity_by_email(&config, "   ").is_none());
    }

    #[test]
    fn default_identity_follows_active_constraints() {
        let mut config = AppConfig::default();
        let id = new_id();
        add_or_update_identity(
            &mut config,
            id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );

        // 未登记的 id 拒绝；None 总可以（取消默认）。
        assert!(matches!(
            set_default_identity(&mut config, Some("ghost")),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(set_default_identity(&mut config, Some(&id)).is_ok());
        assert_eq!(
            config.global.default_identity_id.as_deref(),
            Some(id.as_str())
        );
        assert!(set_default_identity(&mut config, None).is_ok());
        assert_eq!(config.global.default_identity_id, None);

        // 停用的身份不能当默认：先取消默认再停用，重新指定时拒绝。
        assert!(set_default_identity(&mut config, None).is_ok());
        assert!(set_identity_status(&mut config, &id, IdentityStatus::Disabled).is_ok());
        assert!(matches!(
            set_default_identity(&mut config, Some(&id)),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn default_identity_cannot_be_disabled_or_removed_without_replacement() {
        let mut config = AppConfig::default();
        let default_id = new_id();
        let other_id = new_id();
        add_or_update_identity(
            &mut config,
            default_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        add_or_update_identity(
            &mut config,
            other_id.clone(),
            String::new(),
            "Bob".into(),
            "bob@example.com".into(),
            1,
        );
        set_default_identity(&mut config, Some(&default_id)).expect("set default");

        // 停用与删除默认身份都必须先交接默认权。
        assert!(matches!(
            set_identity_status(&mut config, &default_id, IdentityStatus::Disabled),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            remove_identity(&mut config, &default_id, None),
            Err(GitGuardError::InvalidInput(_))
        ));
        // 带替代身份的删除会交接默认与禁止清单（替代身份此时仍为启用）。
        config.global.denied_identity_ids.push(default_id.clone());
        remove_identity(&mut config, &default_id, Some(&other_id))
            .expect("remove with replacement");
        assert_eq!(
            config.global.default_identity_id.as_deref(),
            Some(other_id.as_str())
        );
        assert_eq!(config.global.denied_identity_ids, vec![other_id.clone()]);
        assert!(find_identity(&config, &default_id).is_none());
        // 接手默认位的身份同样不能直接停用；取消默认后才能（软删除思路）。
        assert!(matches!(
            set_identity_status(&mut config, &other_id, IdentityStatus::Disabled),
            Err(GitGuardError::InvalidInput(_))
        ));
        set_default_identity(&mut config, None).expect("clear default");
        assert!(set_identity_status(&mut config, &other_id, IdentityStatus::Disabled).is_ok());
    }

    #[test]
    fn remove_identity_checks_explicit_references() {
        let mut config = AppConfig::default();
        let identity_id = new_id();
        let replacement_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        add_or_update_identity(
            &mut config,
            replacement_id.clone(),
            String::new(),
            "Bob".into(),
            "bob@example.com".into(),
            1,
        );
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
        set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&identity_id),
        )
        .expect("explicit bind");

        // 被显式引用且未给替代：拒绝，配置不变。
        assert!(matches!(
            remove_identity(&mut config, &identity_id, None),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(find_identity(&config, &identity_id).is_some());

        // 给出替代：批量换绑后删除。
        remove_identity(&mut config, &identity_id, Some(&replacement_id))
            .expect("remove with replacement");
        assert!(config
            .identities
            .iter()
            .all(|identity| identity.identity_id != identity_id));
        assert_eq!(
            config.repositories[0].bound_identity_id.as_deref(),
            Some(replacement_id.as_str())
        );
        // 保护开关不受影响。
        assert!(config.repositories[0].push_confirmation_enabled);

        // 未知 id / 替代指向自身都拒绝。
        assert!(matches!(
            remove_identity(&mut config, "ghost", None),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            remove_identity(&mut config, &replacement_id, Some(&replacement_id)),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn remove_identity_refuses_a_disabled_replacement() {
        // 换绑目标必须已登记且启用：否则换过去就是绑到一个停用身份，立刻变成绑定失效。
        let mut config = AppConfig::default();
        let identity_id = new_id();
        let disabled_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        add_or_update_identity(
            &mut config,
            disabled_id.clone(),
            String::new(),
            "Bob".into(),
            "bob@example.com".into(),
            1,
        );
        set_identity_status(&mut config, &disabled_id, IdentityStatus::Disabled).expect("disable");

        assert!(matches!(
            remove_identity(&mut config, &identity_id, Some(&disabled_id)),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(find_identity(&config, &identity_id).is_some());
    }

    #[test]
    fn remove_identity_clears_inherit_reference_bindings() {
        // 继承模式下的历史参考绑定（旧数据直写 bound_identity_id）不阻挡删除，
        // 删除时级联清掉，不留悬空引用。
        let mut config = AppConfig::default();
        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id, true);
        config.repositories[0].bound_identity_id = Some(identity_id.clone());

        remove_identity(&mut config, &identity_id, None).expect("inherit binding must not block");
        assert!(config.identities.is_empty());
        assert_eq!(config.repositories[0].bound_identity_id, None);
        // 保护开关不因解绑而改变。
        assert!(config.repositories[0].push_confirmation_enabled);
    }

    #[test]
    fn referencing_repositories_only_counts_explicit_bindings() {
        let mut config = AppConfig::default();
        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        let explicit_id = new_id();
        add_or_update_repo(
            &mut config,
            "/repos/explicit".into(),
            explicit_id.clone(),
            true,
        );
        set_repo_binding(
            &mut config,
            &explicit_id,
            BindingMode::Explicit,
            Some(&identity_id),
        )
        .expect("bind");
        let inherit_id = new_id();
        add_or_update_repo(&mut config, "/repos/inherit".into(), inherit_id, true);
        config.repositories[1].bound_identity_id = Some(identity_id.clone());

        let references = referencing_repositories(&config, &identity_id);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].canonical_path, "/repos/explicit");
        assert!(referencing_repositories(&config, "ghost").is_empty());
    }

    #[test]
    fn set_repo_binding_validates_targets() {
        let mut config = AppConfig::default();
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );

        // 未知仓库 / 未知身份 / 显式模式缺 id 都拒绝。
        assert!(matches!(
            set_repo_binding(
                &mut config,
                "ghost",
                BindingMode::Explicit,
                Some(&identity_id)
            ),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            set_repo_binding(&mut config, &repo_id, BindingMode::Explicit, Some("ghost")),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(matches!(
            set_repo_binding(&mut config, &repo_id, BindingMode::Explicit, None),
            Err(GitGuardError::InvalidInput(_))
        ));
        // 停用身份不能被显式绑定。
        assert!(set_identity_status(&mut config, &identity_id, IdentityStatus::Disabled).is_ok());
        assert!(matches!(
            set_repo_binding(
                &mut config,
                &repo_id,
                BindingMode::Explicit,
                Some(&identity_id)
            ),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert!(set_identity_status(&mut config, &identity_id, IdentityStatus::Active).is_ok());

        assert!(set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&identity_id)
        )
        .is_ok());
        assert_eq!(config.repositories[0].binding_mode, BindingMode::Explicit);
        assert_eq!(
            config.repositories[0].bound_identity_id.as_deref(),
            Some(identity_id.as_str())
        );

        // 切回继承模式会清空显式绑定。
        assert!(set_repo_binding(&mut config, &repo_id, BindingMode::Inherit, None).is_ok());
        assert_eq!(config.repositories[0].binding_mode, BindingMode::Inherit);
        assert_eq!(config.repositories[0].bound_identity_id, None);
    }

    #[test]
    fn effective_identity_resolves_binding_modes() {
        let mut config = AppConfig::default();
        let default_id = new_id();
        let explicit_id = new_id();
        add_or_update_identity(
            &mut config,
            default_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        add_or_update_identity(
            &mut config,
            explicit_id.clone(),
            String::new(),
            "Bob".into(),
            "bob@example.com".into(),
            1,
        );
        set_default_identity(&mut config, Some(&default_id)).expect("set default");

        let inherit_repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/inherit".into(), inherit_repo_id, true);
        let explicit_repo_id = new_id();
        add_or_update_repo(
            &mut config,
            "/repos/explicit".into(),
            explicit_repo_id.clone(),
            true,
        );
        set_repo_binding(
            &mut config,
            &explicit_repo_id,
            BindingMode::Explicit,
            Some(&explicit_id),
        )
        .expect("bind");

        let inherit = find_repo(&config, "/repos/inherit").expect("repo");
        let (identity, broken) = effective_identity(&config, inherit);
        assert!(!broken);
        assert_eq!(
            identity.map(|i| i.identity_id.as_str()),
            Some(default_id.as_str())
        );

        let explicit = find_repo(&config, "/repos/explicit").expect("repo");
        let (identity, broken) = effective_identity(&config, explicit);
        assert!(!broken);
        assert_eq!(
            identity.map(|i| i.identity_id.as_str()),
            Some(explicit_id.as_str())
        );

        // 显式绑定的身份被停用：绑定失效，禁止静默回落到默认身份。
        set_identity_status(&mut config, &explicit_id, IdentityStatus::Disabled).expect("disable");
        let explicit = find_repo(&config, "/repos/explicit").expect("repo");
        let (identity, broken) = effective_identity(&config, explicit);
        assert!(broken);
        assert!(identity.is_none());

        // 没有默认身份的继承仓库：未绑定，不算失效。
        set_default_identity(&mut config, None).expect("clear default");
        let inherit = find_repo(&config, "/repos/inherit").expect("repo");
        let (identity, broken) = effective_identity(&config, inherit);
        assert!(!broken);
        assert!(identity.is_none());
    }

    #[test]
    fn check_identity_config_covers_every_derived_state() {
        let mut config = AppConfig::default();
        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "Ada@Example.COM".into(),
            1,
        );
        set_default_identity(&mut config, Some(&identity_id)).expect("set default");
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
        // 继承到默认身份且 Git 实际一致（邮箱大小写不敏感、允许首尾空白）。
        assert_eq!(
            check_identity_config(
                &config,
                find_repo(&config, "/repos/a").expect("repo"),
                Some(("  Ada ", "ada@example.com"))
            ),
            IdentityConfigStatus::Aligned
        );
        // Git 实际不同 → 不一致。
        assert_eq!(
            check_identity_config(
                &config,
                find_repo(&config, "/repos/a").expect("repo"),
                Some(("Bob", "bob@example.com"))
            ),
            IdentityConfigStatus::GitConfigMismatch
        );
        // Git 读取失败 → 无法判断，绝不返回「正常」。
        assert_eq!(
            check_identity_config(&config, find_repo(&config, "/repos/a").expect("repo"), None),
            IdentityConfigStatus::Indeterminate
        );
        // Git 里根本没配齐 → 属于实际与预期不符，要提醒用户去修。
        assert_eq!(
            check_identity_config(
                &config,
                find_repo(&config, "/repos/a").expect("repo"),
                Some(("", ""))
            ),
            IdentityConfigStatus::GitConfigMismatch
        );

        // 没有默认身份也没有显式绑定 → 未绑定（即使 Git 里有配置也不算不一致）。
        set_default_identity(&mut config, None).expect("clear default");
        assert_eq!(
            check_identity_config(
                &config,
                find_repo(&config, "/repos/a").expect("repo"),
                Some(("Ada", "ada@example.com"))
            ),
            IdentityConfigStatus::Unbound
        );
        set_default_identity(&mut config, Some(&identity_id)).expect("restore default");

        // 显式绑定的身份被停用 → 绑定失效，且优先级高于 Git 比较与「读取失败」。
        let disabled_id = new_id();
        add_or_update_identity(
            &mut config,
            disabled_id.clone(),
            String::new(),
            "Cid".into(),
            "cid@example.com".into(),
            2,
        );
        set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&disabled_id),
        )
        .expect("bind");
        set_identity_status(&mut config, &disabled_id, IdentityStatus::Disabled).expect("disable");
        assert_eq!(
            check_identity_config(
                &config,
                find_repo(&config, "/repos/a").expect("repo"),
                Some(("Cid", "cid@example.com"))
            ),
            IdentityConfigStatus::BindingBroken
        );
        // 读取失败也不能掩盖绑定失效。
        assert_eq!(
            check_identity_config(&config, find_repo(&config, "/repos/a").expect("repo"), None),
            IdentityConfigStatus::BindingBroken
        );
    }

    #[test]
    fn a_binding_to_a_missing_identity_is_broken_not_inherited() {
        // 配置被手工编辑后绑定指向不存在的 id：按绑定失效报，绝不静默回落到默认身份。
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180,"default_identity_id":"i-default"},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"binding_mode":"Explicit","bound_identity_id":"i-gone"}],"identities":[{"identity_id":"i-default","label":"","name":"Ada","email":"ada@example.com"}]}"#,
        )
        .expect("write edited config");

        let config = load_config_from(&path).expect("edited config should load");
        let repo = find_repo(&config, "/repos/a").expect("repo");
        assert_eq!(
            check_identity_config(&config, repo, Some(("Ada", "ada@example.com"))),
            IdentityConfigStatus::BindingBroken
        );
    }

    #[test]
    fn a_disabled_identity_is_still_matched_by_email_for_policy() {
        // 固化现状（P0 不改策略语义）：停用只约束绑定与展示，邮箱匹配仍命中已登记身份。
        let mut config = AppConfig::default();
        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        set_identity_status(&mut config, &identity_id, IdentityStatus::Disabled).expect("disable");

        assert!(find_identity_by_email(&config, "ADA@example.com").is_some());
        // 但显式绑定会被拒绝。
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
        assert!(matches!(
            set_repo_binding(
                &mut config,
                &repo_id,
                BindingMode::Explicit,
                Some(&identity_id)
            ),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn identity_model_round_trips_with_defaults() {
        // 旧配置文件（没有新字段）读取时全部落到默认值；新字段保存后能往返。
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true}],"identities":[{"identity_id":"i-1","label":"","name":"Ada","email":"ada@example.com"}]}"#,
        )
        .expect("write legacy config");

        let config = load_config_from(&path).expect("legacy identity config should load");
        assert_eq!(config.identities[0].status, IdentityStatus::Active);
        assert_eq!(config.identities[0].created_at_epoch_secs, 0);
        assert_eq!(config.global.default_identity_id, None);
        assert_eq!(config.repositories[0].binding_mode, BindingMode::Inherit);

        save_config_to(&config, &path).expect("save");
        let loaded = load_config_from(&path).expect("reload");
        assert_eq!(loaded, config);
    }

    #[test]
    fn label_validation_rejects_control_characters() {
        assert!(validate_label("").is_ok());
        assert!(validate_label("个人开发").is_ok());
        assert!(validate_label("Ada\u{1}").is_err());
        assert!(validate_label(&"a".repeat(121)).is_err());
    }

    #[test]
    fn remote_snapshot_validates_and_replaces() {
        let mut config = AppConfig::default();
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

        let remotes = vec![RemoteRecord {
            name: "origin".into(),
            url: "https://example.com/a.git".into(),
            fetch_url: Some("https://example.com/a.git".into()),
        }];
        set_remote_snapshot(&mut config, &repo_id, remotes).expect("合法快照应写入成功");
        assert_eq!(config.repositories[0].remotes.len(), 1);

        // 空名称 / 带空白拒绝。
        let bad = vec![RemoteRecord {
            name: "bad name".into(),
            url: "https://example.com/a.git".into(),
            fetch_url: None,
        }];
        assert!(matches!(
            set_remote_snapshot(&mut config, &repo_id, bad),
            Err(GitGuardError::InvalidInput(_))
        ));
        // fetch URL 带控制字符同样拒绝。
        let bad_fetch = vec![RemoteRecord {
            name: "origin".into(),
            url: "https://example.com/a.git".into(),
            fetch_url: Some("https://example.com/a\u{7}.git".into()),
        }];
        assert!(matches!(
            set_remote_snapshot(&mut config, &repo_id, bad_fetch),
            Err(GitGuardError::InvalidInput(_))
        ));
        // 未知仓库 id 拒绝。
        assert!(matches!(
            set_remote_snapshot(&mut config, &new_id(), Vec::new()),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn remote_snapshot_tolerates_records_without_a_fetch_url() {
        // 旧快照没有 fetch_url 字段，读取时为 None（表示「未知」，不是「与 push 相同」）。
        let dir = tempdir();
        let path = temp_config_path(dir.path());
        fs::write(
            &path,
            br#"{"schema_version":1,"global":{"require_confirmation_for_unregistered_repositories":false,"confirmation_timeout_seconds":180},"repositories":[{"repository_id":"r-1","canonical_path":"/repos/a","push_confirmation_enabled":true,"remotes":[{"name":"origin","url":"https://example.com/a.git"}]}],"identities":[]}"#,
        )
        .expect("write legacy config");

        let config = load_config_from(&path).expect("legacy remote snapshot should load");
        let remote = &config.repositories[0].remotes[0];
        assert_eq!(remote.url, "https://example.com/a.git");
        assert_eq!(remote.fetch_url, None);
    }

    #[test]
    fn remote_urls_match_normalizes_trailing_and_case() {
        assert!(remote_urls_match(
            "https://Example.com/team/repo.git",
            "https://example.com/team/repo"
        ));
        assert!(remote_urls_match(
            "  git@github.com:a/b ",
            "git@GitHub.com:a/b"
        ));
        // 不同主机 / 不同路径算变了（fail-closed）。
        assert!(!remote_urls_match(
            "https://example.com/a.git",
            "https://other.com/a"
        ));
        assert!(!remote_urls_match("", "https://example.com/a"));

        // path 大小写敏感：区分大小写的服务端不能把改仓库名当成「没变」。
        assert!(!remote_urls_match(
            "https://example.com/Team/Repo",
            "https://example.com/team/repo"
        ));
        // userinfo 同样敏感：凭据里的用户名改了就是改了地址。
        assert!(!remote_urls_match(
            "https://Ada@example.com/a.git",
            "https://ada@example.com/a"
        ));
        // scheme 与 host 不区分大小写。
        assert!(remote_urls_match(
            "SSH://GITHUB.COM/a/b",
            "ssh://github.com/a/b"
        ));
        // 本地路径没有 host：逐字比较，不做任何大小写归一。
        assert!(!remote_urls_match("/srv/git/Repo.git", "/srv/git/repo"));
        assert!(remote_urls_match("/srv/git/repo", "/srv/git/repo/"));
    }

    #[test]
    fn set_repo_rules_are_unaffected_by_binding() {
        // 回归：绑定模式不影响分支规则等其它字段。
        let mut config = AppConfig::default();
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);
        let rules = vec![BranchRuleConfig {
            pattern: "refs/heads/main".into(),
            decision: Decision::Deny,
        }];
        set_branch_rules(&mut config, &repo_id, rules).expect("rules");

        let identity_id = new_id();
        add_or_update_identity(
            &mut config,
            identity_id.clone(),
            String::new(),
            "Ada".into(),
            "ada@example.com".into(),
            1,
        );
        set_repo_binding(
            &mut config,
            &repo_id,
            BindingMode::Explicit,
            Some(&identity_id),
        )
        .expect("bind");
        assert_eq!(config.repositories[0].branch_rules.len(), 1);

        set_repo_binding(&mut config, &repo_id, BindingMode::Inherit, None).expect("unbind");
        assert_eq!(config.repositories[0].branch_rules.len(), 1);
    }

    #[test]
    fn set_branch_rules_validates_patterns() {
        let mut config = AppConfig::default();
        let repo_id = new_id();
        add_or_update_repo(&mut config, "/repos/a".into(), repo_id.clone(), true);

        let rules = vec![BranchRuleConfig {
            pattern: "refs/heads/main".into(),
            decision: Decision::Deny,
        }];
        set_branch_rules(&mut config, &repo_id, rules).expect("合法规则应写入");
        assert_eq!(config.repositories[0].branch_rules.len(), 1);

        // 带空白的模式拒绝，且不会部分写入。
        let bad = vec![BranchRuleConfig {
            pattern: "refs/heads/has space".into(),
            decision: Decision::Allow,
        }];
        assert!(matches!(
            set_branch_rules(&mut config, &repo_id, bad),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert_eq!(
            config.repositories[0].branch_rules.len(),
            1,
            "校验失败应保留旧规则"
        );
    }
}
