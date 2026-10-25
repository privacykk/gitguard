//! Tauri 桌面容器入口、IPC 服务与命令层。
//!
//! 一次推送确认的完整链路：
//! 1. Git 触发 `pre-push` Hook → `gitguard` CLI；
//! 2. 没有控制终端时（SourceTree、VS Code 等图形客户端），CLI 通过 Unix Socket
//!    把 [`PushConfirmationRequest`] 发到本进程；
//! 3. 本层用 `gitguard-git` 列出待推送提交，保存为「待确认请求」并通知前端；
//! 4. 用户在界面上输入 yes 确认（或取消/超时）；
//! 5. 确认时重新校验 ref 未变化后回 `Confirmed`，由 Hook 放行、原始 `git push`
//!    自己把数据推上去；本进程不执行任何推送。
//!
//! 依赖方向是 `桌面端 → {ipc, config, git, hook} → core`：这里不判断策略，
//! 也不把「隐藏按钮」当作安全控制——CLI 只认 IPC 返回的 `Confirmed`，
//! 其余情况（含本进程未运行）一律拒绝推送。

mod menu;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gitguard_audit::{IdentityAuditAction, IdentityAuditEvent};
use gitguard_config::{
    AppConfig, BindingMode, BranchRuleConfig, HookStatus, IdentityConfig, IdentityStatus,
    RemoteRecord,
};
use gitguard_core::{
    CommitInfo, ConfirmationDecision, Decision, GitGuardError, PushConfirmationRequest,
    PushConfirmationResponse, Result,
};
use gitguard_ipc::{IpcHandler, IpcServer};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType};
use uuid::Uuid;

/// 通知前端「有新的待确认请求」的 Tauri 事件名。
const EVENT_PUSH_REQUEST_RECEIVED: &str = "push-request-received";

/// 主窗口标签，与 `tauri.conf.json` 中的 `app.windows[0].label` 一致。
const MAIN_WINDOW_LABEL: &str = "main";

/// 指定 CLI 二进制路径的环境变量；用于开发与打包后 CLI 不在应用同级目录的场景。
const CLI_PATH_ENV: &str = "GITGUARD_CLI_PATH";

/// CLI 二进制名；Hook 脚本里调用的就是它。
const CLI_BINARY_NAME: &str = "gitguard";

/// 前端可翻译的稳定错误码。命令只返回这些码，不返回面向用户的句子。
const ERROR_CONFIGURATION_UNREADABLE: &str = "configuration_unreadable";
const ERROR_CONFIGURATION_WRITE_FAILED: &str = "configuration_write_failed";
const ERROR_REPOSITORY_NOT_FOUND: &str = "repository_not_found";
const ERROR_HOOK_INSTALL_FAILED: &str = "hook_install_failed";
const ERROR_CLI_NOT_FOUND: &str = "cli_binary_not_found";
const ERROR_NOT_A_REPOSITORY: &str = "not_a_repository";
/// 用户填写的路径不是绝对路径：相对路径会按桌面端进程的当前目录解析，结果不可预期。
const ERROR_PATH_NOT_ABSOLUTE: &str = "path_not_absolute";
const ERROR_NO_PENDING_REQUEST: &str = "no_pending_request";
const ERROR_REQUEST_INVALID: &str = "request_invalid";
const ERROR_INVALID_TIMEOUT: &str = "invalid_timeout";
const ERROR_IPC_UNAVAILABLE: &str = "ipc_unavailable";
const ERROR_INTERNAL: &str = "internal_error";
/// 审计文件存在但无法读取（权限、路径被占用等）；界面据此提示「审计暂不可用」。
const ERROR_AUDIT_UNREADABLE: &str = "audit_unreadable";
/// 诊断摘要写盘失败。
const ERROR_DIAGNOSTICS_WRITE_FAILED: &str = "diagnostics_write_failed";
/// 提交身份字段不合法（名称/邮箱形状不对）。
const ERROR_IDENTITY_INVALID: &str = "identity_invalid";
/// 要引用或删除的身份 id 在配置里不存在。
const ERROR_IDENTITY_NOT_FOUND: &str = "identity_not_found";
/// 身份仍被仓库显式绑定（或它是默认身份）且没有给出接替它的身份。
const ERROR_IDENTITY_IN_USE: &str = "identity_in_use";
/// 分支规则不合法（模式含禁止字符、决策不是稳定取值）。
const ERROR_BRANCH_RULE_INVALID: &str = "branch_rule_invalid";
/// 读取仓库 remote 失败，无法刷新快照。
const ERROR_REMOTE_SYNC_FAILED: &str = "remote_sync_failed";

/// 允许的最小确认超时；0 秒等于立刻失败，对用户没有意义。
const MIN_TIMEOUT_SECONDS: u64 = 1;

/// 允许的最大确认超时（1 小时），避免配置写错导致 Hook 长时间挂住。
const MAX_TIMEOUT_SECONDS: u64 = 3600;

/// 审计页一次读取的事件条数（取最新的一批）。
const AUDIT_PAGE_LIMIT: usize = 200;

/// 身份审计事件的结果稳定码：命令成功。
const IDENTITY_RESULT_OK: &str = "ok";

/// 诊断摘要里附带的最近事件条数。
const DIAGNOSTIC_EVENT_LIMIT: usize = 10;

/// 桌面端比 CLI 更早结束等待的余量。
///
/// CLI 的 socket 读超时在「发出请求之前」就开始计时，桌面端从「收到请求时」才开始，
/// 两者相差一次连接与写入。留出这段余量后，桌面端就不会在 CLI 已经放弃之后才回
/// `Confirmed`——否则界面显示「已确认」，实际推送已被 Hook 拒绝。
const CONFIRMATION_DEADLINE_MARGIN: Duration = Duration::from_millis(250);

/// 桌面端等待时长的下限，避免极短超时被余量削成 0。
const MIN_CONFIRMATION_WAIT: Duration = Duration::from_millis(500);

/// 命令失败时返回给前端的结构：只有一个稳定错误码。
#[derive(Debug, Clone, Copy, Serialize)]
struct CommandError {
    code: &'static str,
}

fn command_error(code: &'static str) -> CommandError {
    CommandError { code }
}

/// 写往 `stderr` 的每一行都先过审计/诊断同一套脱敏与控制字符过滤。
///
/// 桌面端的错误信息常带用户选的路径或 Git 的原始输出（可能含凭据 URL）；
/// CLI 侧的同一约定见 `gitguard-cli::report`，两边复用 `redact_field`，不各写一套规则。
fn warn_line(message: &str) {
    eprintln!("{}", gitguard_audit::redact_field(message));
}

/// 待确认推送的展示数据（前端 `PushConfirmation.vue` 使用）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PushConfirmationView {
    request_id: String,
    repository_path: String,
    remote_name: String,
    remote_url: String,
    /// 与 Hook stdin 的 ref 更新一一对应。
    refs: Vec<RefPreviewView>,
    /// 等待确认的秒数，前端据此显示倒计时。
    timeout_seconds: u64,
    /// 本进程收到请求的时间（Unix 秒），用于计算剩余时间。
    received_at_epoch_secs: u64,
}

/// 单个 ref 的展示数据。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefPreviewView {
    local_ref: String,
    remote_ref: String,
    /// `create` / `update` / `rewrite` / `delete`；前端据此提示风险，不参与任何判定。
    kind: &'static str,
    commits: Vec<CommitInfo>,
}

/// 设置页需要的全部数据，一次命令取回，避免前端多次往返。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    global: GlobalSettingsView,
    repositories: Vec<RepositoryView>,
    /// 已登记的提交身份列表。
    identities: Vec<IdentityView>,
    /// 配置文件损坏等问题的稳定错误码；有值时禁止写盘。
    config_error: Option<&'static str>,
    /// IPC 服务未能启动的错误码；有值时 Hook 一定连不上，推送会被拒绝。
    ipc_error: Option<&'static str>,
    /// 配置文件路径；设置页只读展示，前端不拼接也不猜测。
    config_path: String,
}

/// 全局设置：只影响未登记的仓库与紧急开关。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GlobalSettingsView {
    /// 未登记仓库是否需要推送确认；登记过的仓库各看自己的开关。
    require_confirmation_for_unregistered_repositories: bool,
    confirmation_timeout_seconds: u64,
    /// 紧急禁用：开启后所有 push 一律拒绝。
    emergency_push_disabled: bool,
    /// 显式禁止推送的身份 id 清单。
    denied_identity_ids: Vec<String>,
    /// 全局默认提交身份 id；只作用于继承模式的仓库。
    default_identity_id: Option<String>,
}

/// 仓库列表项。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RepositoryView {
    repository_id: String,
    canonical_path: String,
    push_confirmation_enabled: bool,
    hook_status: HookStatus,
    /// 绑定的提交身份 id（`None` 表示未绑定）。
    bound_identity_id: Option<String>,
    /// 绑定模式的稳定码：`inherit` / `explicit`。
    binding_mode: &'static str,
    /// 配置层的绑定状态：`unbound` / `inherited` / `explicit` / `binding_broken`。
    ///
    /// 这里不读 Git，因此不反映「Git 实际配了什么」；那个结果只能由
    /// `inspect_identity_config` 返回。
    identity_status: &'static str,
    /// 分支规则（前端展示与编辑；判定在 Rust 策略层）。
    branch_rules: Vec<BranchRuleView>,
    /// remote 快照；URL 已脱敏，不暴露内嵌凭据。
    remotes: Vec<RemoteView>,
}

/// 一条分支规则的展示形状：模式 + 稳定决策码（`allow`/`deny`/`confirm`）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BranchRuleView {
    pattern: String,
    decision: &'static str,
}

/// 一条 remote 快照的展示形状；URL 已脱敏。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteView {
    name: String,
    url: String,
    /// fetch URL；与 push URL 相同时为 `None`（不是「没有 fetch URL」）。
    fetch_url: Option<String>,
}

/// 提交身份列表项（committer 元数据，不是远端认证凭据）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityView {
    identity_id: String,
    label: String,
    name: String,
    email: String,
    /// 是否命中全局禁止清单。
    denied: bool,
    /// 启用状态的稳定码：`active` / `disabled`。
    status: &'static str,
    /// 是否为全局默认身份。
    is_default: bool,
    /// 显式绑定到该身份的仓库数量：编辑/删除前的影响面。
    referenced_repo_count: usize,
}

/// 审计页需要的全部数据：文件位置、保留策略与实际事件。
///
/// 事件按「新 → 旧」排列，前端直接渲染；审计只由 CLI 写入，这里只读。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditLogView {
    /// 审计文件路径；界面只读展示，前端不拼接也不猜测。
    path: String,
    retention_days: u64,
    max_entries: usize,
    events: Vec<AuditEventView>,
    /// 无法解析而被跳过的行数；只计数，不猜测内容。
    skipped_lines: usize,
    /// 文件超过读取上限，只展示了尾部。
    truncated: bool,
    /// 审计文件读取失败的稳定错误码。
    load_error: Option<&'static str>,
    /// 配置文件读取失败的错误码，与设置页保持一致。
    config_error: Option<&'static str>,
    /// IPC 服务启动失败的错误码。
    ipc_error: Option<&'static str>,
    /// 身份 / 绑定变更事件（同样按「新 → 旧」排列）。
    identity_events: Vec<IdentityAuditEventView>,
}

/// 单条身份变更事件的前端形状。
///
/// 只记录配置怎么变了：展示名与 id 已在写入时脱敏，时间文本在 Rust 侧格式化。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityAuditEventView {
    timestamp_epoch_secs: u64,
    timestamp: String,
    /// 动作稳定码（`identity_created` / `repository_bound` 等）。
    action: &'static str,
    result_code: String,
    target_label: Option<String>,
    target_id: Option<String>,
    repository_id: Option<String>,
}

/// 一个仓库的身份配置诊断结果。
///
/// 只读：不写 Git 配置、不做网络探测、不参与任何放行判定。
/// `name` / `email` 是用户自己登记的元数据，可以回显；URL 一律脱敏。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityConfigView {
    /// 稳定码：`aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`。
    status: &'static str,
    /// 配置层预期的身份；没有生效身份时为 `None`。
    expected: Option<IdentityFieldView>,
    /// Git 实际生效的身份；读取失败时为 `None`（此时 `status` 为 `indeterminate`）。
    actual: Option<IdentityFieldView>,
    /// 每一层配置的来源；前端据此说明「值从哪里来」。
    layers: Vec<IdentityLayerView>,
    /// 环境变量是否覆盖了提交身份或配置文件位置（只记存在性，不记值）。
    env_override: bool,
    /// 预期与实际不一致；等价于 `status == git_config_mismatch`。
    mismatch: bool,
}

/// 一组 name / email 值（预期或实际）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityFieldView {
    name: Option<String>,
    email: Option<String>,
}

/// 一条 Git 配置项及其来源层。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityLayerView {
    key: String,
    value: String,
    /// 来源层稳定码：`local` / `worktree` / `global` / `system` / `command_line` /
    /// `standard_input` / `unknown`。
    scope: &'static str,
}

/// 单条审计事件的前端形状；字段统一 camelCase，与其它视图一致。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditEventView {
    timestamp_epoch_secs: u64,
    /// 与时间戳等价的 UTC 文本，避免前端各自实现格式化。
    timestamp: String,
    event: &'static str,
    result: &'static str,
    reason_code: String,
    channel: &'static str,
    repository_path: String,
    repository_id: Option<String>,
    remote_name: String,
    remote_url: String,
    request_id: Option<String>,
    ref_count: usize,
}

/// 等待用户决定的推送请求；确认/取消时通过 `decision_tx` 唤醒 IPC 线程。
struct PendingPush {
    request: PushConfirmationRequest,
    view: PushConfirmationView,
    decision_tx: mpsc::Sender<ConfirmationDecision>,
    /// 桌面端自己的确认截止时间，早于 CLI 的等待上限。
    deadline: Instant,
}

/// 用户确认失败的原因，供命令层映射成稳定错误码。
#[derive(Debug)]
enum ConfirmationError {
    /// 请求已超时、已取消，或根本不存在。
    NoPendingRequest,
    /// 确认后 ref 已经变化，不能再放行。
    RefChanged(GitGuardError),
}

/// 只用于写 stderr 日志；程序行为不依赖这段文本。
impl std::fmt::Display for ConfirmationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPendingRequest => {
                write!(formatter, "the confirmation request is no longer pending")
            }
            Self::RefChanged(error) => write!(formatter, "refs changed before the push: {error}"),
        }
    }
}

/// 内存中的配置状态。
struct Configuration {
    config: AppConfig,
    /// 配置文件无法读取时的错误码。此时**禁止写盘**，
    /// 否则会用默认值覆盖用户可能还能手工修复的文件。
    load_error: Option<&'static str>,
}

/// 应用共享状态：Tauri 命令与 IPC 线程都通过它读写配置与待确认请求。
struct AppState {
    config_path: PathBuf,
    /// 审计文件与配置文件同目录，由 CLI 写入、这里只读。
    audit_path: PathBuf,
    configuration: Mutex<Configuration>,
    pending: Mutex<Option<PendingPush>>,
    app_handle: Mutex<Option<AppHandle>>,
    /// IPC 服务启动失败时的稳定错误码。
    ipc_error: Mutex<Option<&'static str>>,
}

/// 取互斥锁；锁中毒时继续使用内部数据。
///
/// 锁中毒意味着某个线程 panic 过，但配置与待确认请求都是普通数据，
/// 继续使用比让整个应用不可用更合理；安全判断不依赖这里的锁状态。
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl RepositoryView {
    fn from_config(config: &AppConfig, repo: &gitguard_config::RepoConfig) -> Self {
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
fn binding_mode_code(mode: BindingMode) -> &'static str {
    match mode {
        BindingMode::Inherit => "inherit",
        BindingMode::Explicit => "explicit",
    }
}

/// 把前端传来的稳定码解析为绑定模式；未知取值拒绝（fail-closed，不默认显式绑定）。
fn parse_binding_mode(code: &str) -> std::result::Result<BindingMode, CommandError> {
    match code {
        "inherit" => Ok(BindingMode::Inherit),
        "explicit" => Ok(BindingMode::Explicit),
        _ => Err(command_error(ERROR_IDENTITY_INVALID)),
    }
}

/// 身份启用状态的稳定码。
fn identity_status_code(status: IdentityStatus) -> &'static str {
    match status {
        IdentityStatus::Active => "active",
        IdentityStatus::Disabled => "disabled",
    }
}

/// 把前端传来的稳定码解析为启用状态；未知取值拒绝。
fn parse_identity_status(code: &str) -> std::result::Result<IdentityStatus, CommandError> {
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
fn binding_state_code(config: &AppConfig, repo: &gitguard_config::RepoConfig) -> &'static str {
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
fn identity_display_name(identity: &IdentityConfig) -> String {
    if identity.label.is_empty() {
        identity.name.clone()
    } else {
        identity.label.clone()
    }
}

/// 把一条身份记录连同全局上下文转成前端视图。
fn identity_view_of(config: &AppConfig, identity: &IdentityConfig) -> IdentityView {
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
fn identities_view(config: &AppConfig) -> Vec<IdentityView> {
    config
        .identities
        .iter()
        .map(|identity| identity_view_of(config, identity))
        .collect()
}

/// 把内部 `Decision` 转成前端可翻译的稳定码；与策略层的取值一致。
fn decision_code(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Deny => "deny",
        Decision::RequireConfirmation => "confirm",
    }
}

/// 把前端传来的稳定码解析为 `Decision`；未知取值拒绝（fail-closed，不默认允许）。
fn parse_decision(code: &str) -> std::result::Result<Decision, CommandError> {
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
    fn from_event(event: &gitguard_audit::AuditEvent) -> Self {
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

impl IdentityAuditEventView {
    /// 把身份变更事件转成前端形状；时区与脱敏已在写入/构造时完成。
    fn from_event(event: &IdentityAuditEvent) -> Self {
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

impl AppState {
    /// 从磁盘加载配置；读取失败时使用默认值并记录错误码，
    /// 之后所有写操作都会拒绝，避免覆盖用户文件。
    fn new(config_path: PathBuf) -> Self {
        let (config, load_error) = match gitguard_config::load_config_from(&config_path) {
            Ok(config) => (config, None),
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not load the configuration at {}: {error}",
                    config_path.display()
                ));
                (AppConfig::default(), Some(ERROR_CONFIGURATION_UNREADABLE))
            }
        };

        // 审计文件由 CLI 写在配置目录里；拿不到父目录时退化为当前目录下的文件名，
        // 读取会失败并映射成 `audit_unreadable`，不会影响任何推送判断。
        let config_dir = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let audit_path = gitguard_audit::audit_file_path(&config_dir);

        Self {
            config_path,
            audit_path,
            configuration: Mutex::new(Configuration { config, load_error }),
            pending: Mutex::new(None),
            app_handle: Mutex::new(None),
            ipc_error: Mutex::new(None),
        }
    }

    /// 记录 IPC 服务启动失败；设置页会据此提示「Hook 无法连接桌面端」。
    fn set_ipc_error(&self, code: &'static str) {
        *lock(&self.ipc_error) = Some(code);
    }

    /// 把内存中的配置写回磁盘；配置曾读取失败时拒绝写入。
    fn persist(&self, configuration: &Configuration) -> Result<()> {
        if let Some(code) = configuration.load_error {
            return Err(GitGuardError::InvalidInput(format!(
                "configuration is not writable because it could not be loaded ({code})"
            )));
        }
        gitguard_config::save_config_to(&configuration.config, &self.config_path)
    }

    /// 组装设置页数据；同时刷新每个仓库的 Hook 健康状态。
    fn settings(&self) -> SettingsView {
        let mut configuration = lock(&self.configuration);

        let mut changed = false;
        for repo in &mut configuration.config.repositories {
            let status = gitguard_hook::check_hook_health(Path::new(&repo.canonical_path));
            if repo.hook_status != status {
                repo.hook_status = status;
                changed = true;
            }
        }
        if changed {
            if let Err(error) = self.persist(&configuration) {
                // 写盘失败不影响展示：内存里的状态仍然是最新的。
                warn_line(&format!(
                    "gitguard: could not save refreshed hook status: {error}"
                ));
            }
        }

        let repositories = configuration
            .config
            .repositories
            .iter()
            .map(|repo| RepositoryView::from_config(&configuration.config, repo))
            .collect();

        SettingsView {
            global: GlobalSettingsView {
                require_confirmation_for_unregistered_repositories: configuration
                    .config
                    .global
                    .require_confirmation_for_unregistered_repositories,
                confirmation_timeout_seconds: configuration
                    .config
                    .global
                    .confirmation_timeout_seconds,
                emergency_push_disabled: configuration.config.global.emergency_push_disabled,
                denied_identity_ids: configuration.config.global.denied_identity_ids.clone(),
                default_identity_id: configuration.config.global.default_identity_id.clone(),
            },
            repositories,
            identities: identities_view(&configuration.config),
            config_error: configuration.load_error,
            ipc_error: *lock(&self.ipc_error),
            config_path: self.config_path.to_string_lossy().into_owned(),
        }
    }

    /// 读取审计文件并整理成审计页数据。
    ///
    /// 推送事件只读不写：它们由 CLI 在推送时写入，这里再写会造成同一次推送出现
    /// 两条互相矛盾的记录（身份变更事件则只由这里写入）。读取失败只返回错误码，
    /// 界面提示「暂不可用」，不影响任何推送判断，也绝不把「读不到」当成「没有发生过推送」。
    fn audit_log(&self) -> AuditLogView {
        let (config_error, ipc_error) = {
            let configuration = lock(&self.configuration);
            (configuration.load_error, *lock(&self.ipc_error))
        };

        let mut events = Vec::new();
        let mut identity_events = Vec::new();
        let mut skipped_lines = 0;
        let mut truncated = false;
        let mut load_error = None;

        match gitguard_audit::read_events_from(&self.audit_path, AUDIT_PAGE_LIMIT) {
            Ok(tail) => {
                // 文件按写入顺序追加（旧 → 新），界面要最新的在上面。
                events = tail
                    .events
                    .iter()
                    .rev()
                    .map(AuditEventView::from_event)
                    .collect();
                identity_events = tail
                    .identity_events
                    .iter()
                    .rev()
                    .map(IdentityAuditEventView::from_event)
                    .collect();
                skipped_lines = tail.skipped_lines;
                truncated = tail.truncated;
            }
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not read the audit log at {}: {error}",
                    self.audit_path.display()
                ));
                load_error = Some(ERROR_AUDIT_UNREADABLE);
            }
        }

        AuditLogView {
            path: self.audit_path.to_string_lossy().into_owned(),
            retention_days: gitguard_audit::RETENTION_DAYS,
            max_entries: gitguard_audit::MAX_RETENTION_ENTRIES,
            events,
            skipped_lines,
            truncated,
            load_error,
            config_error,
            ipc_error,
            identity_events,
        }
    }

    /// 组装诊断摘要所需的字段；渲染与脱敏由 `gitguard-audit` 完成。
    ///
    /// `last_error_code` 是前端刚看到的命令错误码，用于把「用户遇到的报错」
    /// 与「审计里的事件」对上；它只做字符集校验，不会原样拼接。
    fn diagnostics(&self, last_error_code: Option<&str>) -> gitguard_audit::DiagnosticReport {
        let (repositories, protected_repositories, config_error, ipc_error) = {
            let configuration = lock(&self.configuration);
            (
                configuration.config.repositories.len(),
                configuration
                    .config
                    .repositories
                    .iter()
                    .filter(|repo| repo.push_confirmation_enabled)
                    .count(),
                configuration.load_error,
                *lock(&self.ipc_error),
            )
        };

        // 诊断要的是「总量 + 最近几条」，因此先按保留上限读完再截取尾部。
        let (audit_entries, audit_skipped_lines, audit_error, recent_events) =
            match gitguard_audit::read_events_from(
                &self.audit_path,
                gitguard_audit::MAX_RETENTION_ENTRIES,
            ) {
                Ok(tail) => {
                    let entries = tail.events.len();
                    let start = entries.saturating_sub(DIAGNOSTIC_EVENT_LIMIT);
                    (
                        entries,
                        tail.skipped_lines,
                        None,
                        tail.events[start..].to_vec(),
                    )
                }
                Err(error) => {
                    warn_line(&format!(
                        "gitguard: could not read the audit log at {}: {error}",
                        self.audit_path.display()
                    ));
                    (0, 0, Some(ERROR_AUDIT_UNREADABLE.to_string()), Vec::new())
                }
            };

        gitguard_audit::DiagnosticReport {
            generated_at_epoch_secs: now_epoch_secs(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: std::env::consts::OS.to_string(),
            config_path: self.config_path.to_string_lossy().into_owned(),
            config_error: config_error.map(str::to_string),
            ipc_error: ipc_error.map(str::to_string),
            repositories,
            protected_repositories,
            audit_path: self.audit_path.to_string_lossy().into_owned(),
            audit_entries,
            audit_skipped_lines,
            audit_error,
            last_error_code: last_error_code.map(str::to_string),
            recent_events,
        }
    }

    /// 登记仓库并安装 Hook。
    ///
    /// 顺序是「先安装 Hook、后记录配置」：安装失败就不留下「已保护」的假象；
    /// 记录失败时 Hook 已就位，界面上的状态会在下次刷新时修正为真实值。
    ///
    /// 登记成功后会顺手同步一次 remote 快照（见 [`Self::sync_remotes`]）：
    /// 策略层的 `remote_invalid` 只在「确实记录了快照」时才比较名称与 URL，
    /// 不同步就等于让新登记的仓库空转这一层。读不到 remote 只往 `stderr` 记一行，
    /// 不影响登记结果、不阻断 Hook 安装。
    ///
    /// 已经登记过的路径只刷新 Hook 脚本（升级后用来清掉旧脚本的绕过判断），
    /// 沿用原来的 `repository_id` 与保护开关：重新添加不是「关闭保护」的捷径，
    /// 开关只能通过 [`Self::set_protection`] 显式修改。
    fn add_repository(&self, path: &Path, cli: &Path, enabled: bool) -> Result<RepositoryView> {
        // 允许用户选择仓库内的子目录，统一解析成仓库根目录。
        let canonical = gitguard_git::repo_canonical_path(path)?;
        let key = canonical.to_str().ok_or_else(|| {
            GitGuardError::InvalidInput(format!(
                "repository path {} is not valid UTF-8",
                canonical.display()
            ))
        })?;

        let mut configuration = lock(&self.configuration);
        let (repository_id, enabled) = match gitguard_config::find_repo(&configuration.config, key)
        {
            Some(existing) => (
                existing.repository_id.clone(),
                existing.push_confirmation_enabled,
            ),
            None => (Uuid::new_v4().to_string(), enabled),
        };
        // 下面要把 id 交给记录写入，同步快照时还要用它，先留一份。
        let snapshot_repository_id = repository_id.clone();

        // Hook 里的仓库 id 必须与配置记录一致，CLI 才能判断记录是否丢失。
        gitguard_hook::install_hook(&canonical, cli, &repository_id)?;
        let status = gitguard_hook::check_hook_health(&canonical);

        gitguard_config::add_or_update_repo(
            &mut configuration.config,
            key.to_string(),
            repository_id,
            enabled,
        )
        .hook_status = status;

        // 快照读不到不影响登记：没有 remote 的仓库、读失败的 `git remote` 调用
        // 都只留一行 `stderr`，界面按「还没有快照」如实展示。
        match gitguard_git::list_remotes(&canonical) {
            Ok(infos) => {
                let remotes = infos
                    .into_iter()
                    .map(|info| RemoteRecord {
                        name: info.name,
                        url: info.url,
                        fetch_url: info.fetch_url,
                    })
                    .collect();
                if let Err(error) = gitguard_config::set_remote_snapshot(
                    &mut configuration.config,
                    &snapshot_repository_id,
                    remotes,
                ) {
                    warn_line(&format!(
                        "gitguard: could not record the remote snapshot: {error}"
                    ));
                }
            }
            Err(error) => warn_line(&format!(
                "gitguard: could not read the repository remotes: {error}"
            )),
        }

        // 视图需要整份配置（绑定状态要参考全局默认），因此在可变借用结束后再构造。
        let view = gitguard_config::find_repo(&configuration.config, key)
            .map(|repo| RepositoryView::from_config(&configuration.config, repo))
            .ok_or_else(|| {
                GitGuardError::InvalidInput(format!("repository {key} was not recorded"))
            })?;
        self.persist(&configuration)?;

        Ok(view)
    }

    /// 切换某个仓库的推送保护开关。
    fn set_protection(&self, repository_id: &str, enabled: bool) -> Result<()> {
        let mut configuration = lock(&self.configuration);
        let repo = configuration
            .config
            .repositories
            .iter_mut()
            .find(|repo| repo.repository_id == repository_id)
            .ok_or_else(|| {
                GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
            })?;
        repo.push_confirmation_enabled = enabled;
        self.persist(&configuration)
    }

    /// 修改「未登记的仓库是否需要推送确认」。
    ///
    /// 只影响未登记仓库；已登记仓库的开关不会被批量改写。
    fn set_unregistered_protection(&self, enabled: bool) -> Result<()> {
        let mut configuration = lock(&self.configuration);
        configuration
            .config
            .global
            .require_confirmation_for_unregistered_repositories = enabled;
        self.persist(&configuration)
    }

    /// 开关紧急禁用：开启后策略层会拒绝所有 push。
    fn set_emergency(&self, enabled: bool) -> Result<()> {
        let mut configuration = lock(&self.configuration);
        configuration.config.global.emergency_push_disabled = enabled;
        self.persist(&configuration)
    }

    /// 把写盘错误统一映射成稳定错误码；命令层只往下传码，不传句子。
    fn persist_command(
        &self,
        configuration: &Configuration,
        context: &str,
    ) -> std::result::Result<(), CommandError> {
        self.persist(configuration).map_err(|error| {
            warn_line(&format!("gitguard: {context}: {error}"));
            command_error(ERROR_CONFIGURATION_WRITE_FAILED)
        })
    }

    /// 记录一条身份 / 绑定变更事件。
    ///
    /// 写失败只打印一行 stderr，绝不改变已经成功的命令结果——与 CLI 的审计约定一致；
    /// 审计不是安全边界，也不能被用来推断一次推送能不能放行。
    fn record_identity_event(
        &self,
        action: IdentityAuditAction,
        target_label: Option<&str>,
        target_id: Option<&str>,
        repository_id: Option<&str>,
    ) {
        let now = now_epoch_secs();
        let event = IdentityAuditEvent::new(
            now,
            action,
            IDENTITY_RESULT_OK,
            target_label,
            target_id,
            repository_id,
        );
        if let Err(error) = gitguard_audit::append_identity_event_to(&self.audit_path, &event) {
            warn_line(&format!(
                "gitguard: could not record an identity audit event: {error}"
            ));
            return;
        }
        if let Err(error) = gitguard_audit::enforce_retention_at(&self.audit_path, now) {
            warn_line(&format!(
                "gitguard: could not apply the audit retention policy: {error}"
            ));
        }
    }

    /// 新增或更新一个提交身份；按 `identity_id` 命中已有记录。
    ///
    /// 同一邮箱可以有多个身份（不再按邮箱去重）；`identity_id` 为 `None` 时新建。
    /// 字段形状由 config 层的写入边界校验，本层不自己解释邮箱规则。
    fn save_identity(
        &self,
        identity_id: Option<String>,
        label: String,
        name: String,
        email: String,
    ) -> std::result::Result<IdentityView, CommandError> {
        gitguard_config::validate_label(&label)
            .and_then(|()| gitguard_config::validate_identity(&name, &email))
            .map_err(|error| {
                warn_line(&format!("gitguard: rejected an invalid identity: {error}"));
                command_error(ERROR_IDENTITY_INVALID)
            })?;

        let mut configuration = lock(&self.configuration);
        let id = identity_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let is_new = gitguard_config::find_identity(&configuration.config, &id).is_none();
        let identity_id = gitguard_config::add_or_update_identity(
            &mut configuration.config,
            id,
            label,
            name,
            email,
            now_epoch_secs(),
        )
        .identity_id
        .clone();
        let view = gitguard_config::find_identity(&configuration.config, &identity_id)
            .map(|identity| identity_view_of(&configuration.config, identity))
            .ok_or_else(|| command_error(ERROR_IDENTITY_NOT_FOUND))?;
        self.persist_command(&configuration, "could not save the identity")?;
        drop(configuration);

        self.record_identity_event(
            if is_new {
                IdentityAuditAction::IdentityCreated
            } else {
                IdentityAuditAction::IdentityUpdated
            },
            Some(&view.label),
            Some(&identity_id),
            None,
        );
        Ok(view)
    }

    /// 启用 / 停用一条提交身份。
    ///
    /// 停用默认身份会被拒（需先交接默认权），错误码 `identity_invalid`。
    fn set_identity_status(
        &self,
        identity_id: &str,
        status: IdentityStatus,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(identity) = gitguard_config::find_identity(&configuration.config, identity_id)
        else {
            return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
        };
        let label = identity_display_name(identity);
        gitguard_config::set_identity_status(&mut configuration.config, identity_id, status)
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not change the identity status: {error}"
                ));
                command_error(ERROR_IDENTITY_INVALID)
            })?;
        self.persist_command(&configuration, "could not save the identity status")?;
        drop(configuration);

        self.record_identity_event(
            if status == IdentityStatus::Active {
                IdentityAuditAction::IdentityEnabled
            } else {
                IdentityAuditAction::IdentityDisabled
            },
            Some(&label),
            Some(identity_id),
            None,
        );
        Ok(())
    }

    /// 设置（或取消）全局默认提交身份。
    ///
    /// 改默认值只影响继承模式的仓库，绝不回写任何仓库的显式绑定或 Git 配置。
    fn set_default_identity(
        &self,
        identity_id: Option<String>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let label = match &identity_id {
            Some(id) => {
                let Some(identity) = gitguard_config::find_identity(&configuration.config, id)
                else {
                    return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
                };
                Some(identity_display_name(identity))
            }
            None => None,
        };
        gitguard_config::set_default_identity(&mut configuration.config, identity_id.as_deref())
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not set the default identity: {error}"
                ));
                command_error(ERROR_IDENTITY_INVALID)
            })?;
        self.persist_command(&configuration, "could not save the default identity")?;
        drop(configuration);

        self.record_identity_event(
            IdentityAuditAction::IdentityDefaultChanged,
            label.as_deref(),
            identity_id.as_deref(),
            None,
        );
        Ok(())
    }

    /// 删除一个提交身份。
    ///
    /// 被仓库显式引用或它是默认身份时，必须给出已登记且启用的 `replacement`；
    /// 否则不删（错误码 `identity_in_use`），避免留下悬空绑定或静默清空默认身份。
    fn remove_identity(
        &self,
        identity_id: &str,
        replacement: Option<&str>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(identity) = gitguard_config::find_identity(&configuration.config, identity_id)
        else {
            return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
        };
        let label = identity_display_name(identity);
        let is_default =
            configuration.config.global.default_identity_id.as_deref() == Some(identity_id);
        let referenced =
            !gitguard_config::referencing_repositories(&configuration.config, identity_id)
                .is_empty();
        if replacement.is_none() && (is_default || referenced) {
            return Err(command_error(ERROR_IDENTITY_IN_USE));
        }
        if let Some(replacement) = replacement {
            match gitguard_config::find_identity(&configuration.config, replacement) {
                None => return Err(command_error(ERROR_IDENTITY_NOT_FOUND)),
                Some(target) if target.status != IdentityStatus::Active => {
                    return Err(command_error(ERROR_IDENTITY_INVALID));
                }
                Some(_) => {}
            }
        }
        gitguard_config::remove_identity(&mut configuration.config, identity_id, replacement)
            .map_err(|error| {
                warn_line(&format!("gitguard: could not remove the identity: {error}"));
                command_error(ERROR_IDENTITY_IN_USE)
            })?;
        self.persist_command(&configuration, "could not remove the identity")?;
        drop(configuration);

        self.record_identity_event(
            IdentityAuditAction::IdentityRemoved,
            Some(&label),
            Some(identity_id),
            None,
        );
        Ok(())
    }

    /// 把身份加入/移出全局禁止清单；拒绝把不存在的身份加入清单。
    fn set_identity_denied(&self, identity_id: &str, denied: bool) -> Result<()> {
        let mut configuration = lock(&self.configuration);
        if denied && gitguard_config::find_identity(&configuration.config, identity_id).is_none() {
            return Err(GitGuardError::InvalidInput(format!(
                "unknown identity id {identity_id}"
            )));
        }
        let ids = &mut configuration.config.global.denied_identity_ids;
        if denied {
            if !ids.contains(&identity_id.to_string()) {
                ids.push(identity_id.to_string());
            }
        } else {
            ids.retain(|existing| existing != identity_id);
        }
        self.persist(&configuration)
    }

    /// 为仓库设置身份绑定（模式 + 目标身份）。
    ///
    /// 只落配置层的逻辑绑定：不写 Git 配置（那属于 P1 的「应用配置」动作）。
    fn set_repo_binding(
        &self,
        repository_id: &str,
        mode: BindingMode,
        identity_id: Option<String>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(repo) = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        else {
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        };
        let repo_path = repo.canonical_path.clone();
        // 仓库与目标身份分开预检，才能给出可区分的稳定错误码。
        let identity_label = match mode {
            BindingMode::Explicit => {
                let Some(id) = identity_id.as_deref() else {
                    return Err(command_error(ERROR_IDENTITY_INVALID));
                };
                match gitguard_config::find_identity(&configuration.config, id) {
                    None => return Err(command_error(ERROR_IDENTITY_NOT_FOUND)),
                    Some(target) if target.status != IdentityStatus::Active => {
                        return Err(command_error(ERROR_IDENTITY_INVALID));
                    }
                    Some(target) => Some(identity_display_name(target)),
                }
            }
            BindingMode::Inherit => None,
        };
        gitguard_config::set_repo_binding(
            &mut configuration.config,
            repository_id,
            mode,
            identity_id.as_deref(),
        )
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not change the repository binding: {error}"
            ));
            command_error(ERROR_IDENTITY_INVALID)
        })?;
        self.persist_command(&configuration, "could not save the repository binding")?;
        drop(configuration);

        self.record_identity_event(
            if mode == BindingMode::Explicit {
                IdentityAuditAction::RepositoryBound
            } else {
                IdentityAuditAction::RepositoryUnbound
            },
            identity_label.as_deref().or(Some(&repo_path)),
            identity_id.as_deref(),
            Some(repository_id),
        );
        Ok(())
    }

    /// 只读诊断：比对配置层的预期身份与 Git 实际生效值。
    ///
    /// 不写 Git 配置、不做网络探测（不跑 `ssh -T` / `git ls-remote`）；结果只用于展示，
    /// 不参与任何放行判定。Git 读取失败时按 `indeterminate` 报，绝不猜成「正常」。
    fn inspect_identity_config(
        &self,
        repository_id: &str,
    ) -> std::result::Result<IdentityConfigView, CommandError> {
        // 诊断要起 Git 进程，先拷一份配置再释放锁，不拿着 Mutex 跨进程调用。
        let config = lock(&self.configuration).config.clone();
        let Some(repo) = config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        else {
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        };

        let expected = gitguard_config::effective_identity(&config, repo)
            .0
            .map(|identity| IdentityFieldView {
                name: Some(identity.name.clone()),
                email: Some(identity.email.clone()),
            });

        let effective = match gitguard_git::effective_identity(Path::new(&repo.canonical_path)) {
            Ok(effective) => Some(effective),
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not read the effective git identity: {error}"
                ));
                None
            }
        };
        let actual = effective.as_ref().map(|effective| IdentityFieldView {
            name: effective.name.clone(),
            email: effective.email.clone(),
        });
        // 读成功但没配 `user.name` / `user.email`：按空值参与比较（预期与实际不符），
        // 只有「读不到」才是不确定。
        let actual_pair = effective.as_ref().map(|effective| {
            (
                effective.name.as_deref().unwrap_or(""),
                effective.email.as_deref().unwrap_or(""),
            )
        });
        let status = gitguard_config::check_identity_config(&config, repo, actual_pair).as_str();
        let layers = effective
            .as_ref()
            .map(|effective| {
                effective
                    .layers
                    .iter()
                    .map(|entry| IdentityLayerView {
                        key: entry.key.clone(),
                        value: entry.value.clone(),
                        scope: entry.scope.as_str(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let env_override = effective
            .as_ref()
            .is_some_and(|effective| effective.env_override);

        Ok(IdentityConfigView {
            status,
            expected,
            actual,
            layers,
            env_override,
            mismatch: status == "git_config_mismatch",
        })
    }

    /// 整体替换某个仓库的分支规则；模式与决策在 config 写入边界校验。
    fn save_branch_rules(&self, repository_id: &str, rules: Vec<BranchRuleConfig>) -> Result<()> {
        let mut configuration = lock(&self.configuration);
        gitguard_config::set_branch_rules(&mut configuration.config, repository_id, rules)?;
        self.persist(&configuration)
    }

    /// 从仓库实际 remote 刷新登记快照；不执行 push、不判断策略。
    fn sync_remotes(&self, repository_id: &str) -> Result<()> {
        let configuration = lock(&self.configuration);
        let canonical = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
            .map(|repo| PathBuf::from(&repo.canonical_path))
            .ok_or_else(|| {
                GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
            })?;
        drop(configuration);

        let infos = gitguard_git::list_remotes(&canonical)?;
        let remotes = infos
            .into_iter()
            .map(|info| RemoteRecord {
                name: info.name,
                url: info.url,
                fetch_url: info.fetch_url,
            })
            .collect();

        let mut configuration = lock(&self.configuration);
        gitguard_config::set_remote_snapshot(&mut configuration.config, repository_id, remotes)?;
        self.persist(&configuration)
    }

    /// 设置确认超时时间（秒）；超出允许范围一律拒绝，避免配置写错导致 Hook 挂住。
    fn set_timeout(&self, seconds: u64) -> Result<()> {
        if !(MIN_TIMEOUT_SECONDS..=MAX_TIMEOUT_SECONDS).contains(&seconds) {
            return Err(GitGuardError::InvalidInput(format!(
                "timeout must be between {MIN_TIMEOUT_SECONDS} and {MAX_TIMEOUT_SECONDS} seconds"
            )));
        }
        let mut configuration = lock(&self.configuration);
        configuration.config.global.confirmation_timeout_seconds = seconds;
        self.persist(&configuration)
    }

    /// 当前配置下的确认超时时间（秒）。
    fn timeout_seconds(&self) -> u64 {
        lock(&self.configuration)
            .config
            .global
            .confirmation_timeout_seconds
            .clamp(MIN_TIMEOUT_SECONDS, MAX_TIMEOUT_SECONDS)
    }

    /// 取出与 `request_id` 匹配的待确认请求；ID 不匹配时保留现有请求。
    fn take_pending(&self, request_id: &str) -> Option<PendingPush> {
        let mut pending = lock(&self.pending);
        match pending.as_ref() {
            Some(current) if current.view.request_id == request_id => pending.take(),
            _ => None,
        }
    }

    /// 超时后清理待确认请求；只清理同一条，避免误删更新的请求。
    fn clear_pending(&self, request_id: &str) {
        let mut pending = lock(&self.pending);
        if pending
            .as_ref()
            .is_some_and(|current| current.view.request_id == request_id)
        {
            pending.take();
        }
    }

    /// 用户确认：重新校验 ref 后告诉 Hook「已确认」。
    ///
    /// 真正执行推送的是原始 `git push`，本进程不执行任何 Git 命令。
    /// 校验失败时先告诉 Hook「出错」，Hook 因此会拒绝本次 push；
    /// 校验通过才发出 `Confirmed`，Hook 以退出码 0 放行。
    fn confirm_push(&self, request_id: &str) -> std::result::Result<(), ConfirmationError> {
        let pending = self
            .take_pending(request_id)
            .ok_or(ConfirmationError::NoPendingRequest)?;

        // 已经到了桌面端自己的截止时间：CLI 多半已在它的超时边界放弃等待，
        // 此时再回「已确认」只会让界面谎报成功，因此按超时处理。
        if Instant::now() >= pending.deadline {
            let _ = pending.decision_tx.send(ConfirmationDecision::Timeout);
            return Err(ConfirmationError::NoPendingRequest);
        }

        let repo = Path::new(&pending.request.repository_path);
        if let Err(error) =
            gitguard_git::verify_push_preconditions(repo, &pending.request.ref_updates)
        {
            let _ = pending.decision_tx.send(ConfirmationDecision::Error);
            return Err(ConfirmationError::RefChanged(error));
        }

        // Hook 已超时离开时不能再回「已确认」，否则界面显示成功但用户什么都没推。
        if pending
            .decision_tx
            .send(ConfirmationDecision::Confirmed)
            .is_err()
        {
            return Err(ConfirmationError::NoPendingRequest);
        }

        Ok(())
    }

    /// 用户取消：唤醒 Hook 并让它拒绝 push。
    fn cancel_push(&self, request_id: &str) -> bool {
        match self.take_pending(request_id) {
            Some(pending) => {
                let _ = pending.decision_tx.send(ConfirmationDecision::Cancelled);
                true
            }
            None => false,
        }
    }

    /// 通知前端有新的待确认请求，并把窗口带到前台。
    ///
    /// 图形客户端（SourceTree、VS Code）里执行 push 时用户正盯着客户端，
    /// 确认窗口若在后台，很容易一直等到超时。窗口操作只是提醒手段，
    /// 失败不影响安全判断，因此统一忽略错误。app handle 尚未就绪时跳过（前端也会主动查询）。
    fn notify_frontend(&self, view: &PushConfirmationView) {
        let handle = lock(&self.app_handle).clone();
        let Some(handle) = handle else {
            return;
        };
        // 事件只是「刷新提示」，发送失败不影响安全判断。
        let _ = handle.emit(EVENT_PUSH_REQUEST_RECEIVED, view);

        if let Some(window) = handle.get_webview_window(MAIN_WINDOW_LABEL) {
            let _ = window.show();
            let _ = window.set_focus();
            // 窗口已被其它应用遮住时，再请求一次系统级的注意力提示。
            let _ = window.request_user_attention(Some(UserAttentionType::Critical));
        }
    }

    /// 把 Hook 请求整理成展示数据（含每个 ref 的提交列表）。
    ///
    /// 列不出提交就无法让用户判断「要推什么」，因此任何一步失败都返回错误，
    /// 由调用方直接拒绝，而不是让用户盲签。
    fn build_view(
        &self,
        request: &PushConfirmationRequest,
        timeout_seconds: u64,
    ) -> Result<PushConfirmationView> {
        let repo = Path::new(&request.repository_path);
        let mut refs = Vec::with_capacity(request.ref_updates.len());

        for update in &request.ref_updates {
            let kind = if update.is_deletion() {
                "delete"
            } else if update.is_creation() {
                "create"
            } else if gitguard_git::rewrites_remote_history(repo, update) {
                // 非快进更新会丢弃远端提交；无法判断时也归入此类，宁可多提示。
                "rewrite"
            } else {
                "update"
            };
            // 删除远端 ref 时本地没有对象，不需要（也无法）列提交。
            let commits = if update.is_deletion() {
                Vec::new()
            } else {
                // 用请求里的 remote 名排除目标远端已有的提交，避免预览范围与实际不符。
                gitguard_git::list_commits(
                    repo,
                    &request.remote_name,
                    &update.remote_oid,
                    &update.local_oid,
                )?
            };
            refs.push(RefPreviewView {
                local_ref: update.local_ref.clone(),
                remote_ref: update.remote_ref.clone(),
                kind,
                commits,
            });
        }

        Ok(PushConfirmationView {
            request_id: request.request_id.clone(),
            repository_path: request.repository_path.clone(),
            remote_name: request.remote_name.clone(),
            remote_url: request.remote_url.clone(),
            refs,
            timeout_seconds,
            received_at_epoch_secs: now_epoch_secs(),
        })
    }
}

/// IPC 处理器实现：桌面端就是 Hook 的确认服务端。
impl IpcHandler for AppState {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        let request_id = request.request_id.clone();
        let error_response =
            |decision: ConfirmationDecision, message: &str| PushConfirmationResponse {
                request_id: request_id.clone(),
                decision,
                message: message.to_string(),
            };

        // 列不出提交就无法让用户判断「要推什么」，此时只能拒绝。
        let timeout_seconds = self.timeout_seconds();
        let view = match self.build_view(&request, timeout_seconds) {
            Ok(view) => view,
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not preview the push request {request_id}: {error}"
                ));
                return error_response(ConfirmationDecision::Error, "commit list unavailable");
            }
        };

        let (decision_tx, decision_rx) = mpsc::channel();
        let deadline = Instant::now() + confirmation_wait_budget(timeout_seconds);
        {
            let mut pending = lock(&self.pending);
            if let Some(previous) = pending.replace(PendingPush {
                request,
                view: view.clone(),
                decision_tx,
                deadline,
            }) {
                // 同一时间只处理一个请求：新请求到来时，旧请求按取消处理。
                let _ = previous.decision_tx.send(ConfirmationDecision::Cancelled);
            }
        }
        self.notify_frontend(&view);

        match decision_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(decision) => PushConfirmationResponse {
                request_id,
                decision,
                message: String::new(),
            },
            Err(RecvTimeoutError::Timeout) => {
                self.clear_pending(&request_id);
                error_response(ConfirmationDecision::Timeout, "confirmation timed out")
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.clear_pending(&request_id);
                error_response(ConfirmationDecision::Error, "no decision was produced")
            }
        }
    }
}

/// 当前 Unix 时间戳（秒）；仅用于计算倒计时。
fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// 桌面端等待用户决定的时长：比配置值少一段余量，保证回执能在 CLI 放弃前送出。
fn confirmation_wait_budget(timeout_seconds: u64) -> Duration {
    Duration::from_secs(timeout_seconds)
        .saturating_sub(CONFIRMATION_DEADLINE_MARGIN)
        .max(MIN_CONFIRMATION_WAIT)
}

/// 找到要写进 Hook 的 `gitguard` 二进制路径。
///
/// 优先使用 `GITGUARD_CLI_PATH`；否则取当前可执行文件同目录下的 `gitguard`
/// （开发时 `cargo build` 会把它放在 `target/debug/` 里）。
/// 找不到时返回错误，绝不写入一个猜测出来的路径。
fn resolve_cli_binary() -> Result<PathBuf> {
    if let Some(value) = std::env::var_os(CLI_PATH_ENV) {
        let path = PathBuf::from(value);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(GitGuardError::Internal(format!(
            "{CLI_PATH_ENV} must point to an existing absolute path"
        )));
    }

    let exe = std::env::current_exe()
        .map_err(|error| GitGuardError::Io(format!("could not locate the current exe: {error}")))?;
    let dir = exe
        .parent()
        .ok_or_else(|| GitGuardError::Internal("the current exe has no parent directory".into()))?;
    let candidate = dir.join(CLI_BINARY_NAME);
    if candidate.is_file() {
        Ok(candidate)
    } else {
        Err(GitGuardError::Internal(format!(
            "could not find the gitguard CLI next to {}; set {CLI_PATH_ENV}",
            exe.display()
        )))
    }
}

/// 前端通过 `invoke("get_pending_push_request")` 获取当前待确认请求。
#[tauri::command]
fn get_pending_push_request(state: State<'_, Arc<AppState>>) -> Option<PushConfirmationView> {
    lock(&state.pending)
        .as_ref()
        .map(|pending| pending.view.clone())
}

/// 用户点击「确认并推送」。校验放到阻塞线程池，避免卡住界面。
#[tauri::command]
async fn confirm_push(
    request_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let app_state = Arc::clone(state.inner());

    let outcome = tauri::async_runtime::spawn_blocking(move || app_state.confirm_push(&request_id))
        .await
        .map_err(|error| {
            warn_line(&format!("gitguard: the confirmation task failed: {error}"));
            command_error(ERROR_INTERNAL)
        })?;

    outcome.map_err(|error| {
        warn_line(&format!("gitguard: could not confirm the push: {error}"));
        match error {
            ConfirmationError::NoPendingRequest => command_error(ERROR_NO_PENDING_REQUEST),
            ConfirmationError::RefChanged(_) => command_error(ERROR_REQUEST_INVALID),
        }
    })
}

/// 用户点击「取消」。
#[tauri::command]
fn cancel_push(
    request_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    if state.cancel_push(&request_id) {
        Ok(())
    } else {
        Err(command_error(ERROR_NO_PENDING_REQUEST))
    }
}

/// 审计页数据；只读取 CLI 已写入的事件，不产生新记录。
#[tauri::command]
fn get_audit_log(state: State<'_, Arc<AppState>>) -> AuditLogView {
    state.audit_log()
}

/// 生成诊断摘要文本（已脱敏），供前端复制到剪贴板。
///
/// 返回文本而不是路径：前端不需要碰文件系统，也少一条写出凭据的可能路径。
#[tauri::command]
fn build_diagnostics(last_error_code: Option<String>, state: State<'_, Arc<AppState>>) -> String {
    state.diagnostics(last_error_code.as_deref()).render()
}

/// 把诊断摘要写进配置目录，返回实际路径。
#[tauri::command]
fn export_diagnostics(
    last_error_code: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<String, CommandError> {
    let report = state.diagnostics(last_error_code.as_deref());
    let config_dir = state
        .audit_path
        .parent()
        .ok_or_else(|| command_error(ERROR_DIAGNOSTICS_WRITE_FAILED))?;

    gitguard_audit::export_report(&report, config_dir)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not export the diagnostics: {error}"
            ));
            command_error(ERROR_DIAGNOSTICS_WRITE_FAILED)
        })
}

/// 设置页数据（全局设置 + 仓库列表 + 配置/IPC 错误）。
#[tauri::command]
fn get_settings(state: State<'_, Arc<AppState>>) -> SettingsView {
    state.settings()
}

/// 按界面语言重建原生菜单。
///
/// 菜单只是展示层：未知 locale 回落到默认语言，重建失败也只写 stderr，
/// 不影响界面与任何确认或放行判断。
#[tauri::command]
fn set_app_menu(locale: String, app: tauri::AppHandle) -> std::result::Result<(), CommandError> {
    let menu =
        menu::build_menu(&app, menu::MenuLanguage::from_locale(&locale)).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not build the application menu: {error}"
            ));
            command_error(ERROR_INTERNAL)
        })?;

    app.set_menu(menu).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not apply the application menu: {error}"
        ));
        command_error(ERROR_INTERNAL)
    })?;

    Ok(())
}

/// 校验并归一化用户填写的仓库路径。
///
/// 只接受绝对路径：相对路径会按桌面端进程的当前目录解析（从 Finder 启动时通常是 `/`），
/// 结果不可预期。目录是否存在也要先确认，否则 `git rev-parse` 的错误会更难理解。
fn resolve_repository_path(path: &str) -> std::result::Result<PathBuf, CommandError> {
    let target = PathBuf::from(path);
    if !target.is_absolute() {
        return Err(command_error(ERROR_PATH_NOT_ABSOLUTE));
    }
    if !target.is_dir() {
        return Err(command_error(ERROR_NOT_A_REPOSITORY));
    }
    Ok(target)
}

/// 添加仓库并安装 Hook；`enabled` 决定该仓库的推送保护开关。
#[tauri::command]
fn add_repository(
    path: String,
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<RepositoryView, CommandError> {
    let target = resolve_repository_path(&path)?;

    let cli = resolve_cli_binary().map_err(|error| {
        warn_line(&format!("gitguard: {error}"));
        command_error(ERROR_CLI_NOT_FOUND)
    })?;

    state
        .add_repository(&target, &cli, enabled)
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not add repository {path}: {error}"
            ));
            match error {
                GitGuardError::Internal(_) => command_error(ERROR_NOT_A_REPOSITORY),
                _ => command_error(ERROR_HOOK_INSTALL_FAILED),
            }
        })
}

/// 切换仓库的推送保护开关。
#[tauri::command]
fn toggle_repo_protection(
    repository_id: String,
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state
        .set_protection(&repository_id, enabled)
        .map_err(|error| {
            warn_line(&format!("gitguard: could not toggle protection: {error}"));
            if matches!(error, GitGuardError::InvalidInput(_)) {
                command_error(ERROR_REPOSITORY_NOT_FOUND)
            } else {
                command_error(ERROR_CONFIGURATION_WRITE_FAILED)
            }
        })
}

/// 修改未登记仓库的推送确认开关。
#[tauri::command]
fn set_unregistered_protection(
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_unregistered_protection(enabled).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not change the unregistered repository setting: {error}"
        ));
        command_error(ERROR_CONFIGURATION_WRITE_FAILED)
    })
}

/// 设置确认超时时间（秒）。
#[tauri::command]
fn set_confirmation_timeout(
    seconds: u64,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_timeout(seconds).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not set the confirmation timeout: {error}"
        ));
        if matches!(error, GitGuardError::InvalidInput(_)) {
            command_error(ERROR_INVALID_TIMEOUT)
        } else {
            command_error(ERROR_CONFIGURATION_WRITE_FAILED)
        }
    })
}

/// 前端编辑分支规则时传来的稳定形状；决策用可翻译的稳定码表示，
/// 由 [`parse_decision`] 收窄为 `Decision`，避免直接依赖 `Decision` 的序列化格式。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchRuleInput {
    pattern: String,
    decision: String,
}

/// 开关紧急禁用：开启后策略层拒绝所有 push。
#[tauri::command]
fn set_emergency_push_disabled(
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_emergency(enabled).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not change the emergency switch: {error}"
        ));
        command_error(ERROR_CONFIGURATION_WRITE_FAILED)
    })
}

/// 新增或更新一个提交身份（按 id 命中已有记录）。
#[tauri::command]
fn save_identity(
    identity_id: Option<String>,
    label: String,
    name: String,
    email: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityView, CommandError> {
    state.save_identity(identity_id, label, name, email)
}

/// 删除一个提交身份；被引用或是默认身份时必须给出接替者。
#[tauri::command]
fn remove_identity(
    identity_id: String,
    replacement_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.remove_identity(&identity_id, replacement_id.as_deref())
}

/// 启用 / 停用一个提交身份（`status` 取 `active` / `disabled`）。
#[tauri::command]
fn set_identity_status(
    identity_id: String,
    status: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let parsed = parse_identity_status(&status)?;
    state.set_identity_status(&identity_id, parsed)
}

/// 设置（或取消）全局默认提交身份；`identity_id` 为 `None` 表示取消。
#[tauri::command]
fn set_default_identity(
    identity_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_default_identity(identity_id)
}

/// 把身份加入/移出全局禁止清单。
#[tauri::command]
fn set_identity_denied(
    identity_id: String,
    denied: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state
        .set_identity_denied(&identity_id, denied)
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not change the identity deny state: {error}"
            ));
            if matches!(error, GitGuardError::InvalidInput(_)) {
                command_error(ERROR_IDENTITY_NOT_FOUND)
            } else {
                command_error(ERROR_CONFIGURATION_WRITE_FAILED)
            }
        })
}

/// 为仓库设置身份绑定模式（`inherit` / `explicit`）与目标身份。
#[tauri::command]
fn set_repo_binding(
    repository_id: String,
    mode: String,
    identity_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let parsed = parse_binding_mode(&mode)?;
    state.set_repo_binding(&repository_id, parsed, identity_id)
}

/// 只读诊断一个仓库的身份配置（预期 vs Git 实际生效）。
#[tauri::command]
fn inspect_identity_config(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityConfigView, CommandError> {
    state.inspect_identity_config(&repository_id)
}

/// 整体替换某个仓库的分支规则。
#[tauri::command]
fn set_branch_rules(
    repository_id: String,
    rules: Vec<BranchRuleInput>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let mut parsed = Vec::with_capacity(rules.len());
    for rule in rules {
        parsed.push(BranchRuleConfig {
            pattern: rule.pattern,
            decision: parse_decision(&rule.decision)?,
        });
    }
    state
        .save_branch_rules(&repository_id, parsed)
        .map_err(|error| {
            warn_line(&format!("gitguard: could not save branch rules: {error}"));
            if matches!(error, GitGuardError::InvalidInput(_)) {
                command_error(ERROR_BRANCH_RULE_INVALID)
            } else {
                command_error(ERROR_CONFIGURATION_WRITE_FAILED)
            }
        })
}

/// 从仓库实际 remote 刷新登记快照。
#[tauri::command]
fn sync_remotes(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.sync_remotes(&repository_id).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not refresh the remote snapshot: {error}"
        ));
        if matches!(error, GitGuardError::InvalidInput(_)) {
            command_error(ERROR_REPOSITORY_NOT_FOUND)
        } else {
            command_error(ERROR_REMOTE_SYNC_FAILED)
        }
    })
}

/// 启动 IPC 服务；失败时记录稳定错误码，界面会提示「桌面端未被 Hook 使用」。
fn start_ipc_server(state: &Arc<AppState>) -> Option<IpcServer> {
    let socket_path = match gitguard_ipc::default_socket_path() {
        Ok(path) => path,
        Err(error) => {
            warn_line(&format!(
                "gitguard: could not resolve the IPC socket path: {error}"
            ));
            return None;
        }
    };

    match IpcServer::start(socket_path, Arc::clone(state)) {
        Ok(server) => Some(server),
        Err(error) => {
            warn_line(&format!(
                "gitguard: could not start the IPC server: {error}"
            ));
            None
        }
    }
}

/// 构建并启动 Tauri 应用；注册的命令名必须与前端 `invoke` 的名称一致。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 启动期不可恢复错误：拿不到配置目录时 panic，而不是猜测路径，
    // 否则桌面端与 Hook 会读写不同的配置文件。
    let config_path = gitguard_config::config_file_path()
        .expect("the platform configuration directory must be available at startup");

    let state = Arc::new(AppState::new(config_path));

    // 服务必须活到进程退出；`_ipc_server` 在 `run()` 返回后才会被丢弃。
    let ipc_server = start_ipc_server(&state);
    if ipc_server.is_none() {
        state.set_ipc_error(ERROR_IPC_UNAVAILABLE);
    }
    let _ipc_server = ipc_server;

    let setup_state = Arc::clone(&state);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // 菜单只通知前端打开设置页；菜单项本身不承载业务逻辑。
        .on_menu_event(|app, event| {
            if event.id() == menu::SETTINGS_MENU_ID {
                let _ = app.emit(menu::EVENT_OPEN_SETTINGS, ());
            }
        })
        .manage(state)
        .setup(move |app| {
            // 保存 AppHandle，IPC 线程才能向前端推送事件。
            *lock(&setup_state.app_handle) = Some(app.handle().clone());
            // 先用默认语言建好菜单，前端挂载后会按实际界面语言重建一次。
            let menu = menu::build_menu(app.handle(), menu::MenuLanguage::ZhCn)?;
            app.set_menu(menu)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_pending_push_request,
            confirm_push,
            cancel_push,
            get_audit_log,
            build_diagnostics,
            export_diagnostics,
            get_settings,
            set_app_menu,
            add_repository,
            toggle_repo_protection,
            set_unregistered_protection,
            set_confirmation_timeout,
            set_emergency_push_disabled,
            save_identity,
            remove_identity,
            set_identity_status,
            set_default_identity,
            set_identity_denied,
            set_repo_binding,
            inspect_identity_config,
            set_branch_rules,
            sync_remotes,
        ])
        .run(tauri::generate_context!())
        // 启动期不可恢复错误：此时还没有窗口与日志通道，只能 panic 并打印原因。
        .expect("error while running GitGuard");
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;

    /// 临时 Git 仓库，用于验证「添加仓库 → 安装 Hook → 记录配置」。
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
            Self { _temp: temp, root }
        }
    }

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

    /// 在临时仓库里提交一次并返回完整 OID，用于构造快进/非快进的 ref 更新。
    fn commit(repo: &TestRepo, subject: &str) -> String {
        fs::write(repo.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
        git(&repo.root, &["add", "file.txt"]);
        git(&repo.root, &["commit", "-m", subject]);
        git_stdout(&repo.root, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    }

    /// 建立一个使用临时配置文件的状态，绝不读写用户真实配置。
    fn temp_state(temp: &TempDir) -> AppState {
        AppState::new(temp.path().join("config.json"))
    }

    #[test]
    fn push_preview_marks_non_fast_forward_updates_as_rewrites() {
        // 预览只负责提示风险：快进显示 update，非快进（强制更新）显示 rewrite。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        git(&repo.root, &["config", "user.name", "GitGuard Test"]);
        git(
            &repo.root,
            &["config", "user.email", "gitguard@example.invalid"],
        );
        let base = commit(&repo, "base commit");
        git(&repo.root, &["checkout", "-b", "remote-only", &base]);
        let remote = commit(&repo, "remote only commit");
        git(&repo.root, &["checkout", "main"]);
        let local = commit(&repo, "local only commit");

        let request = PushConfirmationRequest {
            request_id: "request-1".into(),
            repository_path: repo.root.to_string_lossy().into_owned(),
            remote_name: "origin".into(),
            remote_url: "git@example.com:team/project.git".into(),
            ref_updates: vec![
                gitguard_core::RefUpdate {
                    local_ref: "refs/heads/main".into(),
                    local_oid: local.clone(),
                    remote_ref: "refs/heads/main".into(),
                    remote_oid: remote,
                },
                gitguard_core::RefUpdate {
                    local_ref: "refs/heads/topic".into(),
                    // 真正的快进：远端只有 base，本地已经包含它。
                    local_oid: local,
                    remote_ref: "refs/heads/topic".into(),
                    remote_oid: base,
                },
            ],
            timestamp_epoch_secs: 0,
        };

        let view = state
            .build_view(&request, MIN_TIMEOUT_SECONDS)
            .expect("preview should build");
        assert_eq!(view.refs[0].kind, "rewrite");
        assert_eq!(view.refs[1].kind, "update");
    }

    #[test]
    fn push_preview_rejects_when_shallow_history_is_missing() {
        // M7 边界：浅克隆里缺远端基线对象时，预览列不出待推送提交，
        // 必须报错拒绝而不是让用户盲签。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        git(&repo.root, &["config", "user.name", "GitGuard Test"]);
        git(
            &repo.root,
            &["config", "user.email", "gitguard@example.invalid"],
        );
        let bare = temp.path().join("remote.git");
        git(
            &repo.root,
            &["init", "--bare", bare.to_str().expect("UTF-8 remote path")],
        );
        git(
            &repo.root,
            &[
                "remote",
                "add",
                "origin",
                bare.to_str().expect("UTF-8 remote path"),
            ],
        );
        commit(&repo, "initial commit");
        git(&repo.root, &["push", "origin", "main"]);
        // 先建浅克隆（graft 在当时的远端尖端），再让远端前进：
        // 新的远端基线落在 graft 之前，浅仓库里没有这个对象。
        git(
            temp.path(),
            &[
                "clone",
                "--depth",
                "1",
                format!("file://{}", bare.to_str().expect("UTF-8 remote path")).as_str(),
                "shallow",
            ],
        );
        let shallow = temp.path().join("shallow");
        fs::write(shallow.join("file.txt"), "shallow change\n").expect("write shallow change");
        git(&shallow, &["add", "file.txt"]);
        git(&shallow, &["commit", "-m", "shallow change"]);
        commit(&repo, "remote advanced after clone");
        git(&repo.root, &["push", "origin", "main"]);
        let remote_tip = git_stdout(&bare, &["rev-parse", "refs/heads/main"])
            .trim()
            .to_owned();
        let local = git_stdout(&shallow, &["rev-parse", "HEAD"])
            .trim()
            .to_owned();

        let request = PushConfirmationRequest {
            request_id: "request-shallow".into(),
            repository_path: shallow.to_string_lossy().into_owned(),
            remote_name: "origin".into(),
            remote_url: "file:///tmp/remote.git".into(),
            ref_updates: vec![gitguard_core::RefUpdate {
                local_ref: "refs/heads/main".into(),
                local_oid: local,
                remote_ref: "refs/heads/main".into(),
                remote_oid: remote_tip,
            }],
            timestamp_epoch_secs: 0,
        };
        let error = state
            .build_view(&request, MIN_TIMEOUT_SECONDS)
            .expect_err("missing history must not produce a preview");
        assert!(matches!(error, GitGuardError::Internal(_)));
    }

    /// 往状态里放一条待确认请求，返回等待决定的一端；`deadline` 用于模拟超时。
    fn insert_pending(state: &AppState, deadline: Instant) -> mpsc::Receiver<ConfirmationDecision> {
        let (decision_tx, decision_rx) = mpsc::channel();
        let request = PushConfirmationRequest {
            request_id: "request-1".into(),
            repository_path: "/tmp/example-repository".into(),
            remote_name: "origin".into(),
            remote_url: "git@example.com:team/project.git".into(),
            ref_updates: Vec::new(),
            timestamp_epoch_secs: 0,
        };
        let view = PushConfirmationView {
            request_id: request.request_id.clone(),
            repository_path: request.repository_path.clone(),
            remote_name: request.remote_name.clone(),
            remote_url: request.remote_url.clone(),
            refs: Vec::new(),
            timeout_seconds: MIN_TIMEOUT_SECONDS,
            received_at_epoch_secs: 0,
        };
        *lock(&state.pending) = Some(PendingPush {
            request,
            view,
            decision_tx,
            deadline,
        });
        decision_rx
    }

    #[test]
    fn state_starts_with_defaults_when_no_config_file_exists() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let settings = state.settings();

        // 未登记的仓库默认不拦截。
        assert!(
            !settings
                .global
                .require_confirmation_for_unregistered_repositories
        );
        assert_eq!(settings.global.confirmation_timeout_seconds, 180);
        assert!(settings.repositories.is_empty());
        assert!(settings.config_error.is_none());
        assert!(settings.ipc_error.is_none());
        assert!(
            settings.config_path.ends_with("config.json"),
            "设置页需要展示实际使用的配置文件路径"
        );
    }

    #[test]
    fn settings_view_exposes_the_config_path_in_camel_case() {
        // 前端按 camelCase 校验 `configPath`；字段名不一致会让设置页整体不可用。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let json = serde_json::to_value(state.settings()).expect("settings should serialize");

        assert_eq!(
            json["configPath"].as_str(),
            Some(state.config_path.to_string_lossy().as_ref())
        );
        assert!(
            json.get("config_path").is_none(),
            "前端不认 snake_case 字段名"
        );
    }

    /// 往临时状态的审计文件里追加一条事件，模拟 CLI 在推送时写出的记录。
    fn append_audit_event(
        state: &AppState,
        subject: &gitguard_audit::AuditSubject,
        created: u64,
        event: gitguard_audit::AuditEventKind,
        result: gitguard_audit::AuditResult,
    ) {
        let record = subject.event(
            created,
            event,
            result,
            gitguard_audit::reason::CONFIRMATION_REQUIRED,
            None,
            gitguard_audit::AuditChannel::Desktop,
        );
        gitguard_audit::append_event_to(&state.audit_path, &record).expect("append audit event");
    }

    #[test]
    fn audit_log_is_empty_before_any_push() {
        // 首次运行没有审计文件是正常情况，不应被渲染成错误。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let log = state.audit_log();

        assert!(log.events.is_empty());
        assert_eq!(log.skipped_lines, 0);
        assert!(!log.truncated);
        assert!(log.load_error.is_none());
        assert!(log.path.ends_with("audit.jsonl"));
        assert_eq!(log.retention_days, gitguard_audit::RETENTION_DAYS);
        assert_eq!(log.max_entries, gitguard_audit::MAX_RETENTION_ENTRIES);
    }

    #[test]
    fn audit_log_lists_newest_first_and_counts_broken_lines() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let subject = gitguard_audit::AuditSubject::new(
            "/tmp/example-repository",
            Some("00000000-0000-4000-8000-000000000000"),
            "origin",
            "https://example.com/team/repo.git",
            1,
        );
        append_audit_event(
            &state,
            &subject,
            1_700_000_000,
            gitguard_audit::AuditEventKind::RequestCreated,
            gitguard_audit::AuditResult::Pending,
        );
        append_audit_event(
            &state,
            &subject,
            1_700_000_010,
            gitguard_audit::AuditEventKind::Confirmed,
            gitguard_audit::AuditResult::Allowed,
        );

        // 被改写或截断的行只计数跳过，不能被猜成一条事件。
        let existing = fs::read_to_string(&state.audit_path).expect("read audit log");
        fs::write(&state.audit_path, format!("{existing}not-json\n")).expect("append broken line");

        let log = state.audit_log();
        assert_eq!(log.events.len(), 2);
        assert_eq!(log.skipped_lines, 1);
        assert_eq!(log.events[0].event, "confirmed");
        assert_eq!(log.events[0].result, "allowed");
        assert_eq!(log.events[1].event, "request_created");
        assert!(log.events[0].timestamp.starts_with("2023-11-14T22:13:30"));
        assert!(log.load_error.is_none());

        // 前端按 camelCase 校验字段。
        let json = serde_json::to_value(&log).expect("audit log should serialize");
        assert!(json["events"][0].get("reasonCode").is_some());
        assert!(json["events"][0].get("reason_code").is_none());
        assert!(json.get("skippedLines").is_some());
    }

    #[test]
    fn audit_log_reports_an_unreadable_file() {
        // 审计文件被目录占位：只能报「不可读」，不能假装「没有事件」。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        fs::create_dir_all(&state.audit_path).expect("occupy the audit path with a directory");

        let log = state.audit_log();
        assert_eq!(log.load_error, Some(ERROR_AUDIT_UNREADABLE));
        assert!(log.events.is_empty());
    }

    #[test]
    fn diagnostics_summary_hides_credentials_and_keeps_the_error_code() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let subject = gitguard_audit::AuditSubject::new(
            "/tmp/example-repository",
            Some("00000000-0000-4000-8000-000000000000"),
            "origin",
            "https://user:super-secret@example.com/team/repo.git",
            1,
        );
        append_audit_event(
            &state,
            &subject,
            1_700_000_000,
            gitguard_audit::AuditEventKind::RequestCreated,
            gitguard_audit::AuditResult::Pending,
        );

        let report = state.diagnostics(Some("request_invalid"));
        let text = report.render();

        assert!(text.contains("last_error_code: request_invalid"));
        assert!(text.contains("audit_entries: 1"));
        assert!(text.contains("https://***@example.com/team/repo.git"));
        assert!(!text.contains("super-secret"));
    }

    #[test]
    fn export_diagnostics_writes_into_the_config_directory() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let report = state.diagnostics(None);
        let config_dir = state.audit_path.parent().expect("audit path has a parent");

        let path = gitguard_audit::export_report(&report, config_dir).expect("export diagnostics");

        assert_eq!(path.parent(), Some(temp.path()));
        let text = fs::read_to_string(&path).expect("read exported report");
        assert!(text.starts_with("gitguard diagnostics\n"));
    }

    #[test]
    fn add_repository_installs_a_hook_and_persists_the_entry() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        assert_eq!(view.hook_status, HookStatus::Healthy);
        assert!(view.push_confirmation_enabled);
        assert_eq!(
            Path::new(&view.canonical_path),
            repo.root.canonicalize().expect("canonicalize repository")
        );

        let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
            .expect("saved config should load");
        assert_eq!(persisted.repositories.len(), 1);
        assert_eq!(
            persisted.repositories[0].canonical_path,
            view.canonical_path
        );
    }

    #[test]
    fn add_repository_records_the_remote_snapshot_without_a_manual_sync() {
        // 回归：新登记的仓库必须自带 remote 快照，否则策略层的 `remote_invalid`
        // 在这一层永远不会触发（空快照被当成「没有可比较的记录」直接放行）。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        git(
            &repo.root,
            &["remote", "add", "origin", "https://example.com/a.git"],
        );
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");
        assert_eq!(view.remotes.len(), 1, "登记时就应该拿到快照");
        assert_eq!(view.remotes[0].name, "origin");

        let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
            .expect("saved config should load");
        assert_eq!(persisted.repositories[0].remotes.len(), 1);

        // 没有 remote 的仓库（上面那些用例的 TestRepo）不能因此登记失败，
        // 快照保持为空，界面按「还没有快照」展示。
        let bare = TestRepo::new();
        let bare_view = state
            .add_repository(&bare.root, &cli, true)
            .expect("repository without remotes should still be registrable");
        assert!(bare_view.remotes.is_empty());
    }

    #[test]
    fn adding_a_registered_repository_keeps_its_switch_and_id() {
        // 回归：升级后按 README 重新添加已登记仓库，只应刷新 Hook 脚本；
        // 表单默认不勾选，但重新添加不得把已经开着的保护静默关掉。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

        let first = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");
        let second = state
            .add_repository(&repo.root, &cli, false)
            .expect("repository should be re-added");

        assert!(second.push_confirmation_enabled, "重新添加不得关闭保护");
        assert_eq!(
            second.repository_id, first.repository_id,
            "同一仓库的记录 id 必须保持稳定"
        );

        // Hook 脚本里的 id 必须与记录一致，否则 CLI 会把它当成记录丢失。
        let script = fs::read_to_string(
            gitguard_hook::hook_paths(&repo.root)
                .expect("resolve hook paths")
                .hook,
        )
        .expect("read installed hook");
        assert!(
            script.contains(&first.repository_id),
            "Hook 必须携带登记记录的 id"
        );
    }

    #[test]
    fn add_repository_reports_not_a_repository_for_plain_directories() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

        let error = state
            .add_repository(temp.path(), &cli, true)
            .expect_err("a plain directory is not a repository");
        assert!(matches!(error, GitGuardError::Internal(_)));
    }

    #[test]
    fn protection_and_timeout_changes_are_persisted() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        state
            .set_protection(&view.repository_id, false)
            .expect("disable protection");
        state.set_timeout(42).expect("set timeout");

        let settings = state.settings();
        assert!(!settings.repositories[0].push_confirmation_enabled);
        assert_eq!(settings.global.confirmation_timeout_seconds, 42);
    }

    #[test]
    fn timeout_must_stay_within_the_allowed_range() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);

        for seconds in [0, MAX_TIMEOUT_SECONDS + 1] {
            assert!(matches!(
                state.set_timeout(seconds),
                Err(GitGuardError::InvalidInput(_))
            ));
        }
        state
            .set_timeout(MIN_TIMEOUT_SECONDS)
            .expect("minimum is allowed");
    }

    #[test]
    fn unregistered_setting_and_add_time_switch_are_persisted() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");

        state
            .set_unregistered_protection(true)
            .expect("change the unregistered setting");
        // 添加时就关闭保护：全局开关不参与，只看该仓库自己的开关。
        let view = state
            .add_repository(&repo.root, &cli, false)
            .expect("repository should be added");

        assert!(!view.push_confirmation_enabled);
        let settings = state.settings();
        assert!(
            settings
                .global
                .require_confirmation_for_unregistered_repositories
        );
        assert!(!settings.repositories[0].push_confirmation_enabled);

        // 落盘后重新加载仍然一致，避免只改了内存。
        let persisted = gitguard_config::load_config_from(&temp.path().join("config.json"))
            .expect("saved config should load");
        assert!(
            persisted
                .global
                .require_confirmation_for_unregistered_repositories
        );
        assert!(!persisted.repositories[0].push_confirmation_enabled);
    }

    #[test]
    fn identity_lifecycle_persists_and_requires_a_replacement_when_in_use() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        let identity = state
            .save_identity(
                None,
                "work".into(),
                "Alice Li".into(),
                "alice@example.com".into(),
            )
            .expect("save identity");
        state
            .set_identity_denied(&identity.identity_id, true)
            .expect("deny identity");
        state
            .set_repo_binding(
                &view.repository_id,
                BindingMode::Explicit,
                Some(identity.identity_id.clone()),
            )
            .expect("bind identity");

        let settings = state.settings();
        assert_eq!(settings.identities.len(), 1);
        assert!(settings.identities[0].denied);
        assert_eq!(settings.identities[0].status, "active");
        assert_eq!(settings.identities[0].referenced_repo_count, 1);
        assert_eq!(settings.repositories[0].binding_mode, "explicit");
        assert_eq!(settings.repositories[0].identity_status, "explicit");
        assert_eq!(
            settings.repositories[0].bound_identity_id.as_deref(),
            Some(identity.identity_id.as_str())
        );

        // 被显式绑定且没给接替者：拒绝删除，绑定与禁止项不变。
        assert!(matches!(
            state.remove_identity(&identity.identity_id, None),
            Err(error) if error.code == ERROR_IDENTITY_IN_USE
        ));
        let settings = state.settings();
        assert_eq!(settings.identities.len(), 1);

        // 给出接替者：换绑与禁止项一起迁移，不留悬空引用。
        let replacement = state
            .save_identity(
                None,
                "personal".into(),
                "Ada".into(),
                "ada@example.com".into(),
            )
            .expect("save replacement");
        state
            .remove_identity(&identity.identity_id, Some(&replacement.identity_id))
            .expect("remove with replacement");
        let settings = state.settings();
        assert_eq!(settings.identities.len(), 1);
        assert_eq!(
            settings.global.denied_identity_ids,
            vec![replacement.identity_id.clone()]
        );
        assert_eq!(
            settings.repositories[0].bound_identity_id.as_deref(),
            Some(replacement.identity_id.as_str())
        );

        // 未知 id 拒绝。
        assert!(matches!(
            state.remove_identity("ghost", None),
            Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
        ));
        // 接替者不存在也拒绝，且不留下半个换绑。
        assert!(matches!(
            state.remove_identity(&replacement.identity_id, Some("ghost")),
            Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
        ));
        assert!(state.settings().identities.len() == 1);
    }

    #[test]
    fn identities_are_keyed_by_id_and_allow_the_same_email() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);

        let first = state
            .save_identity(
                None,
                String::new(),
                "Alice".into(),
                "Alice@Example.com".into(),
            )
            .expect("save first");
        let second = state
            .save_identity(
                None,
                "renamed".into(),
                "Alice Li".into(),
                "  alice@example.com ".into(),
            )
            .expect("save second");

        assert_ne!(
            first.identity_id, second.identity_id,
            "同一邮箱可以登记多个身份（设计 2.1）"
        );
        assert_eq!(state.settings().identities.len(), 2);

        // 按 id 更新的是原记录，不新增也不换 id。
        let updated = state
            .save_identity(
                Some(second.identity_id.clone()),
                "renamed".into(),
                "Alice Li".into(),
                "alice@example.com".into(),
            )
            .expect("update by id");
        assert_eq!(updated.identity_id, second.identity_id);
        assert_eq!(state.settings().identities.len(), 2);

        // 形状非法（邮箱、展示名含控制字符）一律拒绝。
        assert!(matches!(
            state.save_identity(None, String::new(), "Alice".into(), "not-an-email".into()),
            Err(error) if error.code == ERROR_IDENTITY_INVALID
        ));
        assert!(matches!(
            state.save_identity(
                None,
                "bad\u{1}label".into(),
                "Alice".into(),
                "alice@example.com".into()
            ),
            Err(error) if error.code == ERROR_IDENTITY_INVALID
        ));
    }

    #[test]
    fn default_identity_and_status_are_persisted_with_audit_events() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let first = state
            .save_identity(None, String::new(), "Ada".into(), "ada@example.com".into())
            .expect("save first");
        let second = state
            .save_identity(None, "备用".into(), "Bob".into(), "bob@example.com".into())
            .expect("save second");

        state
            .set_default_identity(Some(first.identity_id.clone()))
            .expect("set default");
        let settings = state.settings();
        assert_eq!(
            settings.global.default_identity_id.as_deref(),
            Some(first.identity_id.as_str())
        );
        assert!(settings
            .identities
            .iter()
            .any(|identity| identity.identity_id == first.identity_id && identity.is_default));

        // 默认身份不能直接停用；交接默认位后可以。
        assert!(matches!(
            state.set_identity_status(&first.identity_id, IdentityStatus::Disabled),
            Err(error) if error.code == ERROR_IDENTITY_INVALID
        ));
        state
            .set_default_identity(Some(second.identity_id.clone()))
            .expect("handover");
        state
            .set_identity_status(&first.identity_id, IdentityStatus::Disabled)
            .expect("disable the former default");
        assert_eq!(
            state
                .settings()
                .identities
                .iter()
                .find(|identity| identity.identity_id == first.identity_id)
                .expect("first identity")
                .status,
            "disabled"
        );

        // 停用的身份不能成为默认。
        assert!(matches!(
            state.set_default_identity(Some(first.identity_id.clone())),
            Err(error) if error.code == ERROR_IDENTITY_INVALID
        ));
        assert!(matches!(
            state.set_default_identity(Some("ghost".into())),
            Err(error) if error.code == ERROR_IDENTITY_NOT_FOUND
        ));

        // 身份事件与推送事件共用一个文件，按行形状分派；这里只应有身份行。
        let tail =
            gitguard_audit::read_events_from(&gitguard_audit::audit_file_path(temp.path()), 50)
                .expect("read audit log");
        assert!(tail.events.is_empty(), "身份变更不应产生推送事件");
        let actions: Vec<&str> = tail
            .identity_events
            .iter()
            .map(|event| event.action.as_str())
            .collect();
        assert!(actions.contains(&"identity_created"));
        assert!(actions.contains(&"identity_default_changed"));
        assert!(actions.contains(&"identity_disabled"));
        assert_eq!(tail.skipped_lines, 0, "写入的行都应可解析");
    }

    #[test]
    fn binding_mode_inherit_falls_back_to_the_default_identity_only() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");
        let identity = state
            .save_identity(None, String::new(), "Ada".into(), "ada@example.com".into())
            .expect("save identity");

        // 继承模式 + 有默认身份 → inherited；改默认身份不会回写仓库绑定。
        state
            .set_default_identity(Some(identity.identity_id.clone()))
            .expect("set default");
        assert_eq!(
            state.settings().repositories[0].identity_status,
            "inherited"
        );
        assert_eq!(state.settings().repositories[0].bound_identity_id, None);

        // 切回继承模式会清掉显式绑定；没有默认身份时就是未绑定。
        state
            .set_repo_binding(
                &view.repository_id,
                BindingMode::Explicit,
                Some(identity.identity_id.clone()),
            )
            .expect("explicit bind");
        state
            .set_repo_binding(&view.repository_id, BindingMode::Inherit, None)
            .expect("back to inherit");
        state.set_default_identity(None).expect("clear default");
        let settings = state.settings();
        assert_eq!(settings.repositories[0].binding_mode, "inherit");
        assert_eq!(settings.repositories[0].identity_status, "unbound");

        // 未知取值 fail-closed：既不猜模式也不猜仓库。
        assert!(matches!(
            parse_binding_mode("whatever"),
            Err(error) if error.code == ERROR_IDENTITY_INVALID
        ));
        assert!(matches!(
            state.set_repo_binding("ghost", BindingMode::Inherit, None),
            Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
        ));
    }

    #[test]
    fn inspect_identity_config_is_read_only_and_reports_the_effective_layer() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        git(&repo.root, &["config", "user.name", "Ada Lovelace"]);
        git(&repo.root, &["config", "user.email", "ada@example.com"]);
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        let bound = state
            .save_identity(
                None,
                String::new(),
                "Ada Lovelace".into(),
                "ADA@example.com".into(),
            )
            .expect("save identity");
        state
            .set_repo_binding(
                &view.repository_id,
                BindingMode::Explicit,
                Some(bound.identity_id.clone()),
            )
            .expect("bind");

        let aligned = state
            .inspect_identity_config(&view.repository_id)
            .expect("inspect");
        assert_eq!(aligned.status, "aligned");
        assert!(!aligned.mismatch);
        assert!(aligned
            .layers
            .iter()
            .any(|layer| layer.scope == "local" && layer.key == "user.email"));

        // 改绑另一个身份：Git 实际不会跟着变 → 不一致（只展示，绝不代用户写 Git）。
        let other = state
            .save_identity(None, String::new(), "Bob".into(), "bob@example.com".into())
            .expect("save other");
        state
            .set_repo_binding(
                &view.repository_id,
                BindingMode::Explicit,
                Some(other.identity_id.clone()),
            )
            .expect("rebind");
        let mismatch = state
            .inspect_identity_config(&view.repository_id)
            .expect("inspect again");
        assert_eq!(mismatch.status, "git_config_mismatch");
        assert!(mismatch.mismatch);
        assert_eq!(
            mismatch.expected.expect("expected").name.as_deref(),
            Some("Bob")
        );
        assert_eq!(
            mismatch.actual.expect("actual").email.as_deref(),
            Some("ada@example.com")
        );
        // 诊断是只读的：仓库本地配置没被动过。
        assert_eq!(
            git_stdout(&repo.root, &["config", "--local", "user.email"]).trim(),
            "ada@example.com"
        );

        assert!(matches!(
            state.inspect_identity_config("ghost"),
            Err(error) if error.code == ERROR_REPOSITORY_NOT_FOUND
        ));
    }

    #[test]
    fn sync_remotes_records_a_distinct_fetch_url() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        git(
            &repo.root,
            &["remote", "add", "origin", "https://example.com/a.git"],
        );
        git(
            &repo.root,
            &[
                "remote",
                "set-url",
                "--push",
                "origin",
                "https://push.example.com/a.git",
            ],
        );
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        state.sync_remotes(&view.repository_id).expect("sync");

        let settings = state.settings();
        let remote = &settings.repositories[0].remotes[0];
        assert_eq!(remote.url, "https://push.example.com/a.git");
        assert_eq!(
            remote.fetch_url.as_deref(),
            Some("https://example.com/a.git")
        );
    }

    #[test]
    fn branch_rules_persist_with_stable_decision_codes() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        state
            .save_branch_rules(
                &view.repository_id,
                vec![BranchRuleConfig {
                    pattern: "release/**".into(),
                    decision: Decision::Deny,
                }],
            )
            .expect("save branch rules");

        let settings = state.settings();
        assert_eq!(settings.repositories[0].branch_rules.len(), 1);
        assert_eq!(settings.repositories[0].branch_rules[0].decision, "deny");

        // 空模式不落盘：写入边界校验；未知决策取值 fail-closed。
        assert!(matches!(
            state.save_branch_rules(
                &view.repository_id,
                vec![BranchRuleConfig {
                    pattern: String::new(),
                    decision: Decision::Allow,
                }],
            ),
            Err(GitGuardError::InvalidInput(_))
        ));
        assert_eq!(
            parse_decision("allow").expect("allow parses"),
            Decision::Allow
        );
        assert_eq!(
            parse_decision("maybe")
                .expect_err("unknown decision must be rejected")
                .code,
            ERROR_BRANCH_RULE_INVALID
        );
    }

    #[test]
    fn sync_remotes_snapshots_and_redacts_urls() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let repo = TestRepo::new();
        let cli = temp.path().join("gitguard");
        fs::write(&cli, "#!/bin/sh\n").expect("create fake cli");
        let view = state
            .add_repository(&repo.root, &cli, true)
            .expect("repository should be added");

        git(
            &repo.root,
            &[
                "remote",
                "add",
                "origin",
                "https://user:secret@example.com/team/repo.git",
            ],
        );
        state
            .sync_remotes(&view.repository_id)
            .expect("sync remotes");

        let settings = state.settings();
        assert_eq!(settings.repositories[0].remotes.len(), 1);
        let remote = &settings.repositories[0].remotes[0];
        assert_eq!(remote.name, "origin");
        assert!(
            !remote.url.contains("secret"),
            "snapshot display must be redacted"
        );
    }

    #[test]
    fn relative_repository_paths_are_rejected() {
        let error = resolve_repository_path("relative/repository")
            .expect_err("a relative path must be rejected");
        assert_eq!(error.code, ERROR_PATH_NOT_ABSOLUTE);

        let missing = tempfile::tempdir()
            .expect("create temporary directory")
            .path()
            .join("not-a-repository");
        let error = resolve_repository_path(&missing.to_string_lossy())
            .expect_err("a missing directory must be rejected");
        assert_eq!(error.code, ERROR_NOT_A_REPOSITORY);
    }

    #[test]
    fn unknown_repository_ids_are_rejected() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);

        assert!(matches!(
            state.set_protection("missing-id", true),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn confirmation_view_serializes_commit_fields_for_the_frontend_contract() {
        // 前端按 camelCase 校验待确认请求（`shortSha`）。字段名一旦不一致，
        // 前端会把请求当成「没有待确认请求」而静默忽略，Hook 只能等到超时——
        // 用户看到的现象就是「git push 没有任何反应」。
        let view = PushConfirmationView {
            request_id: "request-1".into(),
            repository_path: "/tmp/repo".into(),
            remote_name: "origin".into(),
            remote_url: "git@example.com:team/project.git".into(),
            refs: vec![RefPreviewView {
                local_ref: "refs/heads/main".into(),
                remote_ref: "refs/heads/main".into(),
                kind: "update",
                commits: vec![CommitInfo {
                    sha: "a".repeat(40),
                    short_sha: "aaaaaaa".into(),
                    author: "Ada".into(),
                    timestamp: "2026-10-24T09:30:00+08:00".into(),
                    subject: "feat: first".into(),
                }],
            }],
            timeout_seconds: 180,
            received_at_epoch_secs: 1_760_000_000,
        };

        let json = serde_json::to_value(&view).expect("the view should serialize to JSON");
        let commit = &json["refs"][0]["commits"][0];
        assert_eq!(commit["shortSha"], "aaaaaaa");
        assert!(
            commit.get("short_sha").is_none(),
            "前端不认 snake_case 字段名"
        );
        assert_eq!(json["requestId"], "request-1");
        assert_eq!(json["refs"][0]["localRef"], "refs/heads/main");
    }

    #[test]
    fn confirming_without_a_pending_request_fails() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);

        assert!(matches!(
            state.confirm_push("unknown-request"),
            Err(ConfirmationError::NoPendingRequest)
        ));
        assert!(!state.cancel_push("unknown-request"));
    }

    #[test]
    fn confirming_after_the_deadline_is_refused() {
        // 回归：CLI 已在自己的超时边界放弃等待时，桌面端不能再回「已确认」，
        // 否则界面提示「原 git push 将继续」，而实际推送早已被拒绝。
        let temp = tempfile::tempdir().expect("create temporary directory");
        let state = temp_state(&temp);
        let decisions = insert_pending(&state, Instant::now() - Duration::from_millis(1));

        assert!(matches!(
            state.confirm_push("request-1"),
            Err(ConfirmationError::NoPendingRequest)
        ));
        // 仍在等待的 Hook 必须收到明确的超时，而不是被静默丢弃。
        assert_eq!(decisions.try_recv(), Ok(ConfirmationDecision::Timeout));
        assert!(lock(&state.pending).is_none(), "过期请求必须被清理");
    }

    #[test]
    fn the_desktop_stops_waiting_before_the_cli_gives_up() {
        // 桌面端的等待时长必须小于 CLI 的超时，回执才来得及送回仍活着的 Hook。
        for seconds in [MIN_TIMEOUT_SECONDS, 60, MAX_TIMEOUT_SECONDS] {
            let budget = confirmation_wait_budget(seconds);
            assert!(
                budget < Duration::from_secs(seconds),
                "{seconds}s 的等待预算必须小于配置值"
            );
            assert!(budget >= MIN_CONFIRMATION_WAIT);
        }
    }

    #[test]
    fn a_corrupt_config_file_is_reported_and_never_overwritten() {
        let temp = tempfile::tempdir().expect("create temporary directory");
        let config_path = temp.path().join("config.json");
        fs::write(&config_path, b"{ not json }").expect("write corrupt config");

        let state = AppState::new(config_path.clone());
        let settings = state.settings();
        assert_eq!(settings.config_error, Some(ERROR_CONFIGURATION_UNREADABLE));

        // 读写都必须拒绝，否则会把用户可能手工可修复的文件覆盖掉。
        assert!(state.set_timeout(30).is_err());
        assert_eq!(
            fs::read(&config_path).expect("config file should be untouched"),
            b"{ not json }"
        );
    }
}
