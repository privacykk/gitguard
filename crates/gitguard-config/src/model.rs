//! 配置的数据模型与 serde 形状：结构体、枚举与默认值。

use gitguard_core::Decision;
use serde::{Deserialize, Serialize};

use crate::SCHEMA_VERSION;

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

#[cfg(test)]
mod tests;
