//! 策略输入/输出类型与稳定原因码：全部是调用方收集好的事实，本模块不做 IO。

use gitguard_core::{Decision, RefUpdate};

use crate::rewrite::RewriteState;

/// 正式策略的稳定原因码：与审计、前端文案一一对应，改动必须同步文档与测试。
pub mod policy_reason {
    /// 紧急禁用生效，所有推送被拒绝。
    pub const EMERGENCY_DISABLED: &str = "emergency_disabled";
    /// Hook 携带的仓库 id 在配置里没有对应登记记录。
    pub const REPOSITORY_RECORD_MISSING: &str = "repository_record_missing";
    /// 提交身份无法判断（读不到提交、邮箱形状非法或多 ref 身份不一致）。
    pub const IDENTITY_UNRESOLVED: &str = "identity_unresolved";
    /// 提交身份命中显式禁止清单。
    pub const IDENTITY_DENIED: &str = "identity_denied";
    /// 分支命中显式禁止规则。
    pub const BRANCH_DENIED: &str = "branch_denied";
    /// 本次 push 会改写（或无法判断是否改写）远端历史，强制确认；
    /// 删除远端 ref 不走这一码，它由分支规则与开关层裁决。
    pub const HIGH_RISK_REWRITE: &str = "high_risk_rewrite";
    /// 目标 remote 相对登记快照已失效或无法判断，不允许沿用旧记录放行。
    pub const REMOTE_INVALID: &str = "remote_invalid";
    /// 分支命中强制确认规则。
    pub const BRANCH_CONFIRMATION: &str = "branch_confirmation";
    /// 分支命中显式允许规则。
    pub const BRANCH_ALLOWED: &str = "branch_allowed";
    /// 仓库登记记录显式关闭了推送保护。
    pub const REPOSITORY_DISABLED: &str = "repository_disabled";
    /// 仓库保护开启，按开关需要确认。
    ///
    /// 故意不用 `confirmation_required`：那是审计命名空间（
    /// `gitguard_audit::reason::CONFIRMATION_REQUIRED`）的码，两者同值会在
    /// 阅读 stderr 与审计时混淆来源。
    pub const REPOSITORY_PROTECTED: &str = "repository_protected";
    /// 未登记仓库回落到全局默认。
    pub const GLOBAL_DEFAULT: &str = "global_default";
}

/// 本次 push 涉及的提交身份（committer email）判断结果。
///
/// 注意：这里只是提交元数据，与 SSH / HTTPS 的远端认证身份无关，
/// 也绝不能被描述成远端身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityState {
    /// 所有待推送提交的 committer email 一致，且能在配置里找到对应身份（携带身份 id）。
    Known(String),
    /// committer email 形状合法，但不属于任何已登记身份。
    Unbound,
    /// 读不到提交、邮箱形状非法，或多个待推送 ref 的提交身份不一致。
    Unresolved,
}

/// 目标 remote 相对登记快照的状态，由调用方比较配置与 `git remote` 后填写。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteState {
    /// 名称与 URL 都与登记快照一致，或者从未登记过快照（沿用现有契约）。
    Valid,
    /// 名称还在但 URL 与快照不一致：旧记录失效。
    UrlChanged,
    /// 快照里找不到这个名称（被删除或从未同步过）。
    NameMissing,
    /// 无法判断（`git remote` 读取失败等）。
    Unknown,
}

/// 一条分支规则：glob 模式 + 决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRule {
    /// 匹配 `remote_ref` 的 glob 模式（支持 `*`、`?`、`**`，
    /// 见 [`glob_matches`](crate::glob_matches)）。
    pub pattern: String,
    /// 命中后的决策（只允许三种显式取值）。
    pub decision: Decision,
}

/// 正式策略评估的输入：全部是调用方收集好的事实，本层不做 IO。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyInput<'a> {
    /// 紧急禁用（全局一键停止所有推送）。
    pub emergency_disabled: bool,
    /// 本次 push 的 ref 更新列表（至少要有一条）。
    pub updates: &'a [RefUpdate],
    /// 与 `updates` 一一对应的改写风险结论。
    pub rewrites: &'a [RewriteState],
    /// Hook 的仓库 id 能否在配置里找到对应登记记录（不带 id 的旧脚本按路径匹配）。
    pub repository_record: Option<&'a str>,
    /// 登记记录里的保护开关：`None` 表示仓库未登记，`Some(false)` 表示显式关闭。
    pub repository_protection: Option<bool>,
    /// 未登记仓库的全局默认；`Allow` 也只会被解释成普通回落，不构成显式放行捷径。
    pub unregistered_default: Decision,
    /// 目标 remote 的登记快照状态。
    pub remote: RemoteState,
    /// 提交身份判断结果。
    pub identity: IdentityState,
    /// 显式禁止推送的身份 id 列表。
    pub denied_identity_ids: &'a [String],
    /// 分支规则（仓库级配置；优先级低于高风险与失效检查）。
    pub branch_rules: &'a [BranchRule],
}
