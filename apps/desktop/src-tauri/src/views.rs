//! 前端视图形状：把配置与审计事件转成 `camelCase` 的展示数据。
//!
//! 这一层只做「取数据 + 形状转换 + 展示前净化」，不做任何策略判断，
//! 也不把未过滤的 Git 输出直接交给界面。

use crate::error::*;
use crate::prelude::*;

/// 待确认推送的展示数据（前端 `PushConfirmation.vue` 使用）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushConfirmationView {
    pub(crate) request_id: String,
    pub(crate) repository_path: String,
    pub(crate) remote_name: String,
    pub(crate) remote_url: String,
    /// 与 Hook stdin 的 ref 更新一一对应。
    pub(crate) refs: Vec<RefPreviewView>,
    /// 等待确认的秒数，前端据此显示倒计时。
    pub(crate) timeout_seconds: u64,
    /// 本进程收到请求的时间（Unix 秒），用于计算剩余时间。
    pub(crate) received_at_epoch_secs: u64,
}

/// 单个 ref 的展示数据。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RefPreviewView {
    pub(crate) local_ref: String,
    pub(crate) remote_ref: String,
    /// `create` / `update` / `rewrite` / `delete`；前端据此提示风险，不参与任何判定。
    pub(crate) kind: &'static str,
    pub(crate) commits: Vec<CommitInfo>,
}

/// 设置页需要的全部数据，一次命令取回，避免前端多次往返。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsView {
    pub(crate) global: GlobalSettingsView,
    pub(crate) repositories: Vec<RepositoryView>,
    /// 已登记的提交身份列表。
    pub(crate) identities: Vec<IdentityView>,
    /// 配置文件损坏等问题的稳定错误码；有值时禁止写盘。
    pub(crate) config_error: Option<&'static str>,
    /// IPC 服务未能启动的错误码；有值时 Hook 一定连不上，推送会被拒绝。
    pub(crate) ipc_error: Option<&'static str>,
    /// 配置文件路径；设置页只读展示，前端不拼接也不猜测。
    pub(crate) config_path: String,
}

/// 全局设置：只影响未登记的仓库与紧急开关。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GlobalSettingsView {
    /// 未登记仓库是否需要推送确认；登记过的仓库各看自己的开关。
    pub(crate) require_confirmation_for_unregistered_repositories: bool,
    pub(crate) confirmation_timeout_seconds: u64,
    /// 紧急禁用：开启后所有 push 一律拒绝。
    pub(crate) emergency_push_disabled: bool,
    /// 显式禁止推送的身份 id 清单。
    pub(crate) denied_identity_ids: Vec<String>,
    /// 全局默认提交身份 id；只作用于继承模式的仓库。
    pub(crate) default_identity_id: Option<String>,
}

/// 仓库列表项。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepositoryView {
    pub(crate) repository_id: String,
    pub(crate) canonical_path: String,
    pub(crate) push_confirmation_enabled: bool,
    pub(crate) hook_status: HookStatus,
    /// 绑定的提交身份 id（`None` 表示未绑定）。
    pub(crate) bound_identity_id: Option<String>,
    /// 绑定模式的稳定码：`inherit` / `explicit`。
    pub(crate) binding_mode: &'static str,
    /// 配置层的绑定状态：`unbound` / `inherited` / `explicit` / `binding_broken`。
    ///
    /// 这里不读 Git，因此不反映「Git 实际配了什么」；那个结果只能由
    /// `inspect_identity_config` 返回。
    pub(crate) identity_status: &'static str,
    /// 分支规则（前端展示与编辑；判定在 Rust 策略层）。
    pub(crate) branch_rules: Vec<BranchRuleView>,
    /// remote 快照；URL 已脱敏，不暴露内嵌凭据。
    pub(crate) remotes: Vec<RemoteView>,
}

/// 一条分支规则的展示形状：模式 + 稳定决策码（`allow`/`deny`/`confirm`）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BranchRuleView {
    pub(crate) pattern: String,
    pub(crate) decision: &'static str,
}

/// 一条 remote 快照的展示形状；URL 已脱敏。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteView {
    pub(crate) name: String,
    pub(crate) url: String,
    /// fetch URL；与 push URL 相同时为 `None`（不是「没有 fetch URL」）。
    pub(crate) fetch_url: Option<String>,
}

/// 提交身份列表项（committer 元数据，不是远端认证凭据）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityView {
    pub(crate) identity_id: String,
    pub(crate) label: String,
    pub(crate) name: String,
    pub(crate) email: String,
    /// 是否命中全局禁止清单。
    pub(crate) denied: bool,
    /// 启用状态的稳定码：`active` / `disabled`。
    pub(crate) status: &'static str,
    /// 是否为全局默认身份。
    pub(crate) is_default: bool,
    /// 显式绑定到该身份的仓库数量：编辑/删除前的影响面。
    pub(crate) referenced_repo_count: usize,
}

/// 审计页需要的全部数据：文件位置、保留策略与实际事件。
///
/// 三类事件按「新 → 旧」排列，前端直接渲染：推送事件由 CLI 写入，身份与
/// 配置变更事件由本进程在写盘成功后写入，这里对推送事件只读。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuditLogView {
    /// 审计文件路径；界面只读展示，前端不拼接也不猜测。
    pub(crate) path: String,
    pub(crate) retention_days: u64,
    pub(crate) max_entries: usize,
    pub(crate) events: Vec<AuditEventView>,
    /// 无法解析而被跳过的行数；只计数，不猜测内容。
    pub(crate) skipped_lines: usize,
    /// 文件超过读取上限，只展示了尾部。
    pub(crate) truncated: bool,
    /// 审计文件读取失败的稳定错误码。
    pub(crate) load_error: Option<&'static str>,
    /// 配置文件读取失败的错误码，与设置页保持一致。
    pub(crate) config_error: Option<&'static str>,
    /// IPC 服务启动失败的错误码。
    pub(crate) ipc_error: Option<&'static str>,
    /// 身份 / 绑定变更事件（同样按「新 → 旧」排列）。
    pub(crate) identity_events: Vec<IdentityAuditEventView>,
    /// 配置变更事件（仓库开关、分支规则、超时、紧急禁用；同样按「新 → 旧」排列）。
    pub(crate) config_events: Vec<ConfigAuditEventView>,
}

/// 单条身份变更事件的前端形状。
///
/// 只记录配置怎么变了：展示名与 id 已在写入时脱敏，时间文本在 Rust 侧格式化。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityAuditEventView {
    pub(crate) timestamp_epoch_secs: u64,
    pub(crate) timestamp: String,
    /// 动作稳定码（`identity_created` / `repository_bound` 等）。
    pub(crate) action: &'static str,
    pub(crate) result_code: String,
    pub(crate) target_label: Option<String>,
    pub(crate) target_id: Option<String>,
    pub(crate) repository_id: Option<String>,
}

/// 「应用配置」前的差异预览：目标层固定是仓库本地配置（`--local`）。
///
/// 只用于让用户确认要改哪个仓库、改前 / 改后值是什么；写入与否由
/// `apply_identity_config` 在确认后执行，界面状态不构成任何放行依据。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityApplyPreviewView {
    pub(crate) repository_id: String,
    pub(crate) repository_path: String,
    /// 配置层预期的身份（展示名与提交邮箱）。
    pub(crate) expected_name: String,
    pub(crate) expected_email: String,
    /// Git 实际生效的 `user.name` / `user.email`（读不到时为 `None`）。
    pub(crate) current_name: Option<String>,
    pub(crate) current_email: Option<String>,
    /// 仓库本地配置当前值（写入会覆盖的就是它）。
    pub(crate) local_name: Option<String>,
    pub(crate) local_email: Option<String>,
    /// 存在可能覆盖提交身份的环境变量（只记存在性，不含值）。
    pub(crate) env_override: bool,
    /// `check_identity_config` 的稳定状态码（aligned / git_config_mismatch / ...）。
    pub(crate) status: &'static str,
}

/// 单条配置变更事件的前端形状。
///
/// 只记录「哪个配置变了」：动作码与对象标签已脱敏，具体取值（超时秒数、
/// 规则模式与决策、开关新状态）不进入审计，也不出现在这个形状里。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigAuditEventView {
    pub(crate) timestamp_epoch_secs: u64,
    pub(crate) timestamp: String,
    /// 动作稳定码（`repository_protection_changed` / `branch_rules_changed` 等）。
    pub(crate) action: &'static str,
    pub(crate) result_code: String,
    pub(crate) target_label: Option<String>,
    pub(crate) target_id: Option<String>,
    pub(crate) repository_id: Option<String>,
}

/// 一个仓库的身份配置诊断结果。
///
/// 只读：不写 Git 配置、不做网络探测、不参与任何放行判定。
/// `name` / `email` 是用户自己登记的元数据，可以回显；URL 一律脱敏。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityConfigView {
    /// 稳定码：`aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`。
    pub(crate) status: &'static str,
    /// 配置层预期的身份；没有生效身份时为 `None`。
    pub(crate) expected: Option<IdentityFieldView>,
    /// Git 实际生效的身份；读取失败时为 `None`（此时 `status` 为 `indeterminate`）。
    pub(crate) actual: Option<IdentityFieldView>,
    /// 每一层配置的来源；前端据此说明「值从哪里来」。
    pub(crate) layers: Vec<IdentityLayerView>,
    /// 环境变量是否覆盖了提交身份或配置文件位置（只记存在性，不记值）。
    pub(crate) env_override: bool,
    /// 预期与实际不一致；等价于 `status == git_config_mismatch`。
    pub(crate) mismatch: bool,
}

/// 一组 name / email 值（预期或实际）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityFieldView {
    pub(crate) name: Option<String>,
    pub(crate) email: Option<String>,
}

/// 一条 Git 配置项及其来源层。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdentityLayerView {
    pub(crate) key: String,
    pub(crate) value: String,
    /// 来源层稳定码：`local` / `worktree` / `global` / `system` / `command_line` /
    /// `standard_input` / `unknown`。
    pub(crate) scope: &'static str,
}

/// 单条审计事件的前端形状；字段统一 camelCase，与其它视图一致。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuditEventView {
    pub(crate) timestamp_epoch_secs: u64,
    /// 与时间戳等价的 UTC 文本，避免前端各自实现格式化。
    pub(crate) timestamp: String,
    pub(crate) event: &'static str,
    pub(crate) result: &'static str,
    pub(crate) reason_code: String,
    pub(crate) channel: &'static str,
    pub(crate) repository_path: String,
    pub(crate) repository_id: Option<String>,
    pub(crate) remote_name: String,
    pub(crate) remote_url: String,
    pub(crate) request_id: Option<String>,
    pub(crate) ref_count: usize,
}

impl RepositoryView {
    pub(crate) fn from_config(config: &AppConfig, repo: &gitguard_config::RepoConfig) -> Self {
        Self {
            repository_id: repo.repository_id.clone(),
            canonical_path: repo.canonical_path.clone(),
            push_confirmation_enabled: repo.push_confirmation_enabled,
            hook_status: repo.hook_status,
            bound_identity_id: repo.bound_identity_id.clone(),
            binding_mode: binding_mode_code(repo.binding_mode),
            identity_status: binding_state_code(config, repo),
            branch_rules: repo
                .branch_rules
                .iter()
                .map(|rule| BranchRuleView {
                    pattern: rule.pattern.clone(),
                    decision: decision_code(rule.decision),
                })
                .collect(),
            remotes: repo
                .remotes
                .iter()
                .map(|remote| RemoteView {
                    name: remote.name.clone(),
                    url: gitguard_audit::redact_url(&remote.url),
                    fetch_url: remote.fetch_url.as_deref().map(gitguard_audit::redact_url),
                })
                .collect(),
        }
    }
}

/// 绑定模式的稳定码。
pub(crate) fn binding_mode_code(mode: BindingMode) -> &'static str {
    match mode {
        BindingMode::Inherit => "inherit",
        BindingMode::Explicit => "explicit",
    }
}

/// 把前端传来的稳定码解析为绑定模式；未知取值拒绝（fail-closed，不默认显式绑定）。
pub(crate) fn parse_binding_mode(code: &str) -> std::result::Result<BindingMode, CommandError> {
    match code {
        "inherit" => Ok(BindingMode::Inherit),
        "explicit" => Ok(BindingMode::Explicit),
        _ => Err(command_error(ERROR_IDENTITY_INVALID)),
    }
}

/// 身份启用状态的稳定码。
pub(crate) fn identity_status_code(status: IdentityStatus) -> &'static str {
    match status {
        IdentityStatus::Active => "active",
        IdentityStatus::Disabled => "disabled",
    }
}

/// 把前端传来的稳定码解析为启用状态；未知取值拒绝。
pub(crate) fn parse_identity_status(
    code: &str,
) -> std::result::Result<IdentityStatus, CommandError> {
    match code {
        "active" => Ok(IdentityStatus::Active),
        "disabled" => Ok(IdentityStatus::Disabled),
        _ => Err(command_error(ERROR_IDENTITY_INVALID)),
    }
}

/// 配置层的绑定状态（不读 Git）。
///
/// 与 `gitguard_config::check_identity_config(config, repo, None)` 的方向一致：
/// 绑定失效必须比「未绑定 / 已绑定」更优先地报出来，不能静默回落。
pub(crate) fn binding_state_code(
    config: &AppConfig,
    repo: &gitguard_config::RepoConfig,
) -> &'static str {
    let (identity, broken) = gitguard_config::effective_identity(config, repo);
    if broken {
        return "binding_broken";
    }
    match (identity, repo.binding_mode) {
        (None, _) => "unbound",
        (Some(_), BindingMode::Explicit) => "explicit",
        (Some(_), BindingMode::Inherit) => "inherited",
    }
}

/// 审计与提示用的身份展示名：没有填展示名时退回 `user.name`。
pub(crate) fn identity_display_name(identity: &IdentityConfig) -> String {
    if identity.label.is_empty() {
        identity.name.clone()
    } else {
        identity.label.clone()
    }
}

/// 把一条身份记录连同全局上下文转成前端视图。
pub(crate) fn identity_view_of(config: &AppConfig, identity: &IdentityConfig) -> IdentityView {
    let identity_id = &identity.identity_id;
    IdentityView {
        identity_id: identity_id.clone(),
        label: identity.label.clone(),
        name: identity.name.clone(),
        email: identity.email.clone(),
        denied: config
            .global
            .denied_identity_ids
            .iter()
            .any(|denied| denied == identity_id),
        status: identity_status_code(identity.status),
        is_default: config.global.default_identity_id.as_deref() == Some(identity_id),
        referenced_repo_count: gitguard_config::referencing_repositories(config, identity_id).len(),
    }
}

/// 把配置里的身份列表转成前端视图，并标出禁止/默认/被引用状态。
pub(crate) fn identities_view(config: &AppConfig) -> Vec<IdentityView> {
    config
        .identities
        .iter()
        .map(|identity| identity_view_of(config, identity))
        .collect()
}

/// 把内部 `Decision` 转成前端可翻译的稳定码；与策略层的取值一致。
pub(crate) fn decision_code(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Deny => "deny",
        Decision::RequireConfirmation => "confirm",
    }
}

/// 把前端传来的稳定码解析为 `Decision`；未知取值拒绝（fail-closed，不默认允许）。
pub(crate) fn parse_decision(code: &str) -> std::result::Result<Decision, CommandError> {
    match code {
        "allow" => Ok(Decision::Allow),
        "deny" => Ok(Decision::Deny),
        "confirm" => Ok(Decision::RequireConfirmation),
        _ => Err(command_error(ERROR_BRANCH_RULE_INVALID)),
    }
}

impl AuditEventView {
    /// 把存储层的枚举转成前端可翻译的稳定字符串。
    ///
    /// 时间文本在 Rust 侧生成：审计文件里写的是 Unix 秒，前端不自己算时区。
    pub(crate) fn from_event(event: &gitguard_audit::AuditEvent) -> Self {
        Self {
            timestamp_epoch_secs: event.timestamp_epoch_secs,
            timestamp: gitguard_audit::format_epoch_utc(event.timestamp_epoch_secs),
            event: event.event.as_str(),
            result: event.result.as_str(),
            reason_code: event.reason_code.clone(),
            channel: event.channel.as_str(),
            repository_path: event.repository_path.clone(),
            repository_id: event.repository_id.clone(),
            remote_name: event.remote_name.clone(),
            remote_url: event.remote_url.clone(),
            request_id: event.request_id.clone(),
            ref_count: event.ref_count,
        }
    }
}

impl ConfigAuditEventView {
    /// 把配置变更事件转成前端形状；时区与脱敏已在写入/构造时完成。
    pub(crate) fn from_event(event: &ConfigAuditEvent) -> Self {
        Self {
            timestamp_epoch_secs: event.timestamp_epoch_secs,
            timestamp: gitguard_audit::format_epoch_utc(event.timestamp_epoch_secs),
            action: event.action.as_str(),
            result_code: event.result_code.clone(),
            target_label: event.target_label.clone(),
            target_id: event.target_id.clone(),
            repository_id: event.repository_id.clone(),
        }
    }
}

impl IdentityAuditEventView {
    /// 把身份变更事件转成前端形状；时区与脱敏已在写入/构造时完成。
    pub(crate) fn from_event(event: &IdentityAuditEvent) -> Self {
        Self {
            timestamp_epoch_secs: event.timestamp_epoch_secs,
            timestamp: gitguard_audit::format_epoch_utc(event.timestamp_epoch_secs),
            action: event.action.as_str(),
            result_code: event.result_code.clone(),
            target_label: event.target_label.clone(),
            target_id: event.target_id.clone(),
            repository_id: event.repository_id.clone(),
        }
    }
}

/// 过滤提交元数据里的控制字符与 bidi 控制符。
///
/// `gitguard-git` 保持只读原始数据；展示层统一过 [`gitguard_audit::sanitize_text`]，
/// 与终端通道一致——Vue 的转义只防 HTML 注入，不防 bidi 伪造显示顺序。
pub(crate) fn sanitize_commit(commit: CommitInfo) -> CommitInfo {
    CommitInfo {
        sha: commit.sha,
        short_sha: commit.short_sha,
        author: gitguard_audit::sanitize_text(&commit.author),
        timestamp: commit.timestamp,
        subject: gitguard_audit::sanitize_text(&commit.subject),
    }
}
