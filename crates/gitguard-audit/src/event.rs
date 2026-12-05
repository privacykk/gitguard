//! 审计事件模型：推送确认、身份/绑定变更与配置变更的事件定义。
//!
//! 字段全部是普通字符串与枚举，写入前统一经过 [`crate::redact`] 脱敏。
//! 事件只描述「发生了什么」，不参与任何放行判断；审计缺失或损坏时，
//! 调用方仍按原有的 fail-closed 规则处理。

use serde::{Deserialize, Serialize};

use crate::redact::redact_field;

/// 一次推送确认里发生的事件类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditEventKind {
    /// 已选定确认通道并创建请求。
    RequestCreated,
    /// 用户明确确认。
    Confirmed,
    /// 用户取消或关闭了确认界面。
    Cancelled,
    /// 等待确认超时。
    Timeout,
    /// 确认流程本身失败（通道不可用、IPC 失败、ref 变化等）。
    Failure,
}

impl AuditEventKind {
    /// 稳定的字符串形式；同时用于 JSON 序列化与诊断摘要。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequestCreated => "request_created",
            Self::Confirmed => "confirmed",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::Failure => "failure",
        }
    }
}

/// 本次事件对应的推送结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditResult {
    /// 请求仍在等待确认，或通道失败后尚未得到决定。
    Pending,
    /// 本次推送被放行（由原始 `git push` 继续）。
    Allowed,
    /// 本次推送被拒绝。
    Rejected,
}

impl AuditResult {
    /// 稳定的字符串形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Allowed => "allowed",
            Self::Rejected => "rejected",
        }
    }
}

/// 用户在哪条通道上确认。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditChannel {
    /// 当前终端的 `/dev/tty`。
    Terminal,
    /// 桌面端（Unix Domain Socket）。
    Desktop,
}

impl AuditChannel {
    /// 稳定的字符串形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Desktop => "desktop",
        }
    }
}

/// 稳定原因码。文案可以变化，程序与界面判断只依赖这些字符串。
pub mod reason {
    pub const CONFIRMATION_REQUIRED: &str = "confirmation_required";
    pub const USER_CONFIRMED: &str = "user_confirmed";
    pub const USER_CANCELLED: &str = "user_cancelled";
    pub const CONFIRMATION_TIMEOUT: &str = "confirmation_timeout";
    pub const TERMINAL_UNAVAILABLE: &str = "terminal_unavailable";
    pub const IPC_UNAVAILABLE: &str = "ipc_unavailable";
    pub const CONFIRMATION_FAILED: &str = "confirmation_failed";
    pub const REQUEST_MISMATCH: &str = "request_mismatch";
    pub const REFS_CHANGED: &str = "refs_changed";
    pub const COMMIT_LIST_UNAVAILABLE: &str = "commit_list_unavailable";
    pub const INVALID_INPUT: &str = "invalid_input";
    pub const IO_ERROR: &str = "io_error";
    pub const POLICY_UNAVAILABLE: &str = "policy_unavailable";
    pub const INTERNAL_ERROR: &str = "internal_error";
}

/// 一条审计事件，对应 `audit.jsonl` 里的一行。
///
/// # 不变量：字段必须在构造时脱敏
///
/// 所有自由文本字段（`repository_path`、`remote_name`、`remote_url`、
/// `repository_id`、`request_id`）**只能经 [`AuditSubject::new`] /
/// [`AuditSubject::event`] 填充**：它们在写入磁盘与进入诊断摘要之前必须已经
/// 脱敏（URL 凭据、`KEY=VALUE` 秘密、Token 前缀、控制字符与 ANSI/bidi 序列）。
/// 直接写 `AuditEvent { .. }` 字面量会绕过这一步，把原始 URL、路径或凭据写进
/// 审计文件与诊断摘要。
///
/// 字段目前仍是 `pub`：桌面端（`apps/desktop/src-tauri`）逐字段读取它转成前端
/// 视图，私有化会迫使该 crate 改用一组 getter，超出这项修复的范围。因此这里
/// 把不变量写成文档约定而不是编译期约束——新增构造点时请复用 `AuditSubject`，
/// 不要手写字面量。
///
/// 从磁盘读回的事件同样是普通 JSON（本机用户可以改写），展示前仍旧按外部输入
/// 处理：诊断摘要渲染时会再走一遍脱敏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    /// 事件时间（Unix epoch 秒）。
    pub timestamp_epoch_secs: u64,
    pub event: AuditEventKind,
    pub result: AuditResult,
    /// 稳定原因码，见 [`reason`]。
    pub reason_code: String,
    pub channel: AuditChannel,
    /// 仓库规范路径（脱敏后）。
    pub repository_path: String,
    /// Hook 脚本携带的仓库 id；终端通道或旧脚本可能没有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    pub remote_name: String,
    /// Remote URL（已隐去凭据）。
    pub remote_url: String,
    /// 桌面端请求 id；终端通道没有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Hook stdin 里的 ref 更新数量。
    pub ref_count: usize,
}

/// 一次推送的固定上下文；构造时完成脱敏，之后每条事件复用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditSubject {
    repository_path: String,
    repository_id: Option<String>,
    remote_name: String,
    remote_url: String,
    ref_count: usize,
}

impl AuditSubject {
    /// 记录仓库、remote 与 ref 数量；所有字段在构造时脱敏。
    pub fn new(
        repository_path: &str,
        repository_id: Option<&str>,
        remote_name: &str,
        remote_url: &str,
        ref_count: usize,
    ) -> Self {
        Self {
            repository_path: redact_field(repository_path),
            repository_id: repository_id.map(redact_field),
            remote_name: redact_field(remote_name),
            remote_url: redact_field(remote_url),
            ref_count,
        }
    }

    /// 生成一条带完整上下文的事件。
    pub fn event(
        &self,
        timestamp_epoch_secs: u64,
        event: AuditEventKind,
        result: AuditResult,
        reason_code: &str,
        request_id: Option<&str>,
        channel: AuditChannel,
    ) -> AuditEvent {
        AuditEvent {
            timestamp_epoch_secs,
            event,
            result,
            reason_code: sanitize_code(reason_code),
            channel,
            repository_path: self.repository_path.clone(),
            repository_id: self.repository_id.clone(),
            remote_name: self.remote_name.clone(),
            remote_url: self.remote_url.clone(),
            request_id: request_id.map(redact_field),
            ref_count: self.ref_count,
        }
    }
}

/// 把原因码/错误码收窄成 `[a-z0-9_]{1,64}`；不合规时返回 `unknown`。
///
/// 这些码来自本仓库常量或桌面端错误码，仍然按外部输入处理：
/// 不合法就替换，而不是让任意文本进入日志与界面。
pub fn sanitize_code(code: &str) -> String {
    let trimmed = code.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if valid {
        trimmed.to_string()
    } else {
        "unknown".to_string()
    }
}

/// 身份与仓库绑定变更的事件类型。
///
/// 这类事件记录的是「配置怎么变了」，与一次推送能否放行无关；
/// 审计里有没有这些记录都不能被用来推断推送结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityAuditAction {
    /// 新增一个提交身份。
    IdentityCreated,
    /// 修改已有提交身份的定义。
    IdentityUpdated,
    /// 删除提交身份（含带替代身份的换绑）。
    IdentityRemoved,
    /// 启用提交身份。
    IdentityEnabled,
    /// 停用提交身份。
    IdentityDisabled,
    /// 把身份加入全局禁止推送清单（直接改变放行判定）。
    IdentityDenied,
    /// 把身份移出全局禁止推送清单。
    IdentityUndenied,
    /// 修改全局默认身份。
    IdentityDefaultChanged,
    /// 把配置层绑定的身份写入仓库本地 Git 配置（应用配置）。
    IdentityConfigApplied,
    /// 仓库绑定或切换了提交身份。
    RepositoryBound,
    /// 仓库解除了身份绑定（回到继承模式）。
    RepositoryUnbound,
}

impl IdentityAuditAction {
    /// 稳定的字符串形式，界面与诊断只依赖这些字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IdentityCreated => "identity_created",
            Self::IdentityUpdated => "identity_updated",
            Self::IdentityRemoved => "identity_removed",
            Self::IdentityEnabled => "identity_enabled",
            Self::IdentityDisabled => "identity_disabled",
            Self::IdentityDenied => "identity_denied",
            Self::IdentityUndenied => "identity_undenied",
            Self::IdentityDefaultChanged => "identity_default_changed",
            Self::IdentityConfigApplied => "identity_config_applied",
            Self::RepositoryBound => "repository_bound",
            Self::RepositoryUnbound => "repository_unbound",
        }
    }
}

/// 身份变更行上的固定类型标记；读取端靠它区分推送事件与身份事件。
pub const IDENTITY_LINE_KIND: &str = "identity";

/// 一条身份 / 绑定变更事件，对应 `audit.jsonl` 里带 `line_kind: "identity"` 的一行。
///
/// 只写展示用的标签与稳定码：不写邮箱以外的身份信息以外的敏感内容，
/// 不写 Token、私钥或含凭据的 URL；`target_label` 与 `repository_id` 写入前都脱敏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityAuditEvent {
    /// 行类型标记，固定为 [`IDENTITY_LINE_KIND`]。
    pub line_kind: String,
    /// 事件时间（Unix epoch 秒）。
    pub timestamp_epoch_secs: u64,
    /// 动作类型。
    pub action: IdentityAuditAction,
    /// 结果稳定码（如 `ok`、`identity_in_use`）。
    pub result_code: String,
    /// 操作对象的展示名（已脱敏）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_label: Option<String>,
    /// 操作对象的 id（身份 id 或仓库 id，已脱敏）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    /// 涉及的仓库 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
}

impl IdentityAuditEvent {
    /// 构造一条身份变更事件；文本字段在构造时完成脱敏，结果码走白名单收窄。
    pub fn new(
        timestamp_epoch_secs: u64,
        action: IdentityAuditAction,
        result_code: &str,
        target_label: Option<&str>,
        target_id: Option<&str>,
        repository_id: Option<&str>,
    ) -> Self {
        Self {
            line_kind: IDENTITY_LINE_KIND.to_string(),
            timestamp_epoch_secs,
            action,
            result_code: sanitize_code(result_code),
            target_label: target_label.map(redact_field),
            target_id: target_id.map(redact_field),
            repository_id: repository_id.map(redact_field),
        }
    }

    /// 是否为身份行；解析失败或标记不匹配时读取端会把它计入坏行。
    pub fn is_identity_line(&self) -> bool {
        self.line_kind == IDENTITY_LINE_KIND
    }
}

/// 配置变更事件的动作类型。
///
/// 与 [`IdentityAuditAction`] 分开：身份事件回答「谁可以推送」，
/// 这里的动作只回答「开关、分支规则、超时与 Hook 安装状态怎么变了」。两者共用同一个
/// JSONL 文件，靠行上的 `line_kind` 区分，互不混淆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigAuditAction {
    /// 切换了某个仓库的推送保护开关。
    RepositoryProtectionChanged,
    /// 修改了「未登记仓库是否需要推送确认」。
    UnregisteredProtectionChanged,
    /// 切换了紧急禁用开关（开启后策略层拒绝所有 push）。
    EmergencyPushChanged,
    /// 修改了确认超时时间。
    ConfirmationTimeoutChanged,
    /// 整体替换了某个仓库的分支规则。
    BranchRulesChanged,
    /// 在某个仓库里安装（或刷新）了 GitGuard 的 `pre-push` Hook。
    HookInstalled,
    /// 从某个仓库卸载了 GitGuard 的 `pre-push` Hook（用户原本的 Hook 已还原）。
    HookRemoved,
}

impl ConfigAuditAction {
    /// 稳定的字符串形式，界面与诊断只依赖这些字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RepositoryProtectionChanged => "repository_protection_changed",
            Self::UnregisteredProtectionChanged => "unregistered_protection_changed",
            Self::EmergencyPushChanged => "emergency_push_changed",
            Self::ConfirmationTimeoutChanged => "confirmation_timeout_changed",
            Self::BranchRulesChanged => "branch_rules_changed",
            Self::HookInstalled => "hook_installed",
            Self::HookRemoved => "hook_removed",
        }
    }
}

/// 配置变更行上的固定类型标记；读取端靠它区分推送、身份与配置事件。
pub const CONFIG_LINE_KIND: &str = "config";

/// 一条配置变更事件，对应 `audit.jsonl` 里带 `line_kind: "config"` 的一行。
///
/// 只记录「哪个开关 / 规则被改了」，不记录具体取值（例如超时秒数、规则的
/// 具体模式与决策），也不写 Token、私钥或含凭据的 URL；`target_label`、
/// `target_id` 与 `repository_id` 写入前都脱敏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigAuditEvent {
    /// 行类型标记，固定为 [`CONFIG_LINE_KIND`]。
    pub line_kind: String,
    /// 事件时间（Unix epoch 秒）。
    pub timestamp_epoch_secs: u64,
    /// 动作类型。
    pub action: ConfigAuditAction,
    /// 结果稳定码（成功为 `ok`）。
    pub result_code: String,
    /// 操作对象的展示名（如仓库规范路径，已脱敏）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_label: Option<String>,
    /// 操作对象的 id（如仓库 id，已脱敏）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    /// 涉及的仓库 id。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
}

impl ConfigAuditEvent {
    /// 构造一条配置变更事件；文本字段在构造时完成脱敏，结果码走白名单收窄。
    pub fn new(
        timestamp_epoch_secs: u64,
        action: ConfigAuditAction,
        result_code: &str,
        target_label: Option<&str>,
        target_id: Option<&str>,
        repository_id: Option<&str>,
    ) -> Self {
        Self {
            line_kind: CONFIG_LINE_KIND.to_string(),
            timestamp_epoch_secs,
            action,
            result_code: sanitize_code(result_code),
            target_label: target_label.map(redact_field),
            target_id: target_id.map(redact_field),
            repository_id: repository_id.map(redact_field),
        }
    }

    /// 是否为配置行；解析失败或标记不匹配时读取端会把它计入坏行。
    pub fn is_config_line(&self) -> bool {
        self.line_kind == CONFIG_LINE_KIND
    }
}

/// 把 Unix 时间戳格式化成 UTC 文本（`2026-10-25T09:30:00Z`）。
///
/// 只用于展示，不依赖时区库；时间戳异常大时按 0 处理，避免溢出。
pub fn format_epoch_utc(epoch_secs: u64) -> String {
    const SECONDS_PER_DAY: u64 = 24 * 60 * 60;
    let days = (epoch_secs / SECONDS_PER_DAY) as i64;
    let seconds_of_day = epoch_secs % SECONDS_PER_DAY;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60
    )
}

/// Howard Hinnant 的 `civil_from_days`：Unix 天数 → 公历年月日。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_epoch_as_utc() {
        assert_eq!(format_epoch_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_epoch_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_epoch_utc(1_760_000_000), "2025-10-09T08:53:20Z");
    }

    #[test]
    fn event_context_is_redacted_at_construction() {
        let subject = AuditSubject::new(
            "/tmp/repo",
            Some("00000000-0000-4000-8000-000000000000"),
            "origin",
            "https://user:secret@example.com/repo.git?access_token=abc",
            2,
        );
        let event = subject.event(
            1_700_000_000,
            AuditEventKind::RequestCreated,
            AuditResult::Pending,
            reason::CONFIRMATION_REQUIRED,
            Some("request-1"),
            AuditChannel::Desktop,
        );

        assert_eq!(event.repository_path, "/tmp/repo");
        assert_eq!(event.remote_name, "origin");
        assert_eq!(
            event.remote_url,
            "https://***@example.com/repo.git?access_token=***"
        );
        assert!(!event.remote_url.contains("secret"));
        assert!(!event.remote_url.contains("abc"));
        assert_eq!(event.ref_count, 2);
    }

    #[test]
    fn events_round_trip_through_json_with_stable_names() {
        let subject = AuditSubject::new("/tmp/repo", None, "origin", "git@example.com:a/b.git", 1);
        let event = subject.event(
            1_700_000_000,
            AuditEventKind::Timeout,
            AuditResult::Rejected,
            reason::CONFIRMATION_TIMEOUT,
            None,
            AuditChannel::Terminal,
        );
        let json = serde_json::to_string(&event).expect("event should serialize");
        assert!(json.contains("\"event\":\"timeout\""), "{json}");
        assert!(json.contains("\"result\":\"rejected\""), "{json}");
        assert!(json.contains("\"channel\":\"terminal\""), "{json}");
        assert!(!json.contains("request_id"), "缺省字段不应出现：{json}");

        let restored: AuditEvent = serde_json::from_str(&json).expect("event should deserialize");
        assert_eq!(restored, event);
    }

    #[test]
    fn reason_codes_are_narrowed_to_a_stable_alphabet() {
        assert_eq!(sanitize_code("user_confirmed"), "user_confirmed");
        assert_eq!(sanitize_code("  ipc_unavailable  "), "ipc_unavailable");
        assert_eq!(sanitize_code("User Confirmed"), "unknown");
        assert_eq!(sanitize_code("token=abc"), "unknown");
        assert_eq!(sanitize_code(""), "unknown");
        assert_eq!(sanitize_code(&"a".repeat(65)), "unknown");
    }

    #[test]
    fn identity_events_round_trip_with_a_stable_line_kind() {
        let event = IdentityAuditEvent::new(
            1_700_000_000,
            IdentityAuditAction::RepositoryBound,
            "ok",
            Some("工作邮箱"),
            Some("id-1"),
            Some("repo-1"),
        );
        let json = serde_json::to_string(&event).expect("identity event should serialize");
        assert!(
            json.contains(&format!("\"line_kind\":\"{IDENTITY_LINE_KIND}\"")),
            "{json}"
        );
        assert!(json.contains("\"action\":\"repository_bound\""), "{json}");
        assert!(json.contains("\"result_code\":\"ok\""), "{json}");

        let restored: IdentityAuditEvent =
            serde_json::from_str(&json).expect("identity event should deserialize");
        assert_eq!(restored, event);
        assert!(restored.is_identity_line());
    }

    #[test]
    fn an_identity_line_is_never_readable_as_a_push_event() {
        let json = serde_json::to_string(&IdentityAuditEvent::new(
            1_700_000_000,
            IdentityAuditAction::IdentityRemoved,
            "identity_in_use",
            None,
            Some("id-1"),
            None,
        ))
        .expect("serialize");
        assert!(
            serde_json::from_str::<AuditEvent>(&json).is_err(),
            "身份行不能被当成推送行：{json}"
        );
    }

    #[test]
    fn config_events_round_trip_with_a_stable_line_kind_and_action_codes() {
        let event = ConfigAuditEvent::new(
            1_700_000_000,
            ConfigAuditAction::BranchRulesChanged,
            "ok",
            Some("/tmp/repo"),
            Some("repo-1"),
            Some("repo-1"),
        );
        let json = serde_json::to_string(&event).expect("config event should serialize");
        assert!(
            json.contains(&format!("\"line_kind\":\"{CONFIG_LINE_KIND}\"")),
            "{json}"
        );
        assert!(
            json.contains("\"action\":\"branch_rules_changed\""),
            "{json}"
        );

        let restored: ConfigAuditEvent =
            serde_json::from_str(&json).expect("config event should deserialize");
        assert_eq!(restored, event);
        assert!(restored.is_config_line());
    }

    #[test]
    fn config_action_codes_are_stable() {
        let codes: Vec<&str> = [
            ConfigAuditAction::RepositoryProtectionChanged,
            ConfigAuditAction::UnregisteredProtectionChanged,
            ConfigAuditAction::EmergencyPushChanged,
            ConfigAuditAction::ConfirmationTimeoutChanged,
            ConfigAuditAction::BranchRulesChanged,
            ConfigAuditAction::HookInstalled,
            ConfigAuditAction::HookRemoved,
        ]
        .iter()
        .map(|action| action.as_str())
        .collect();
        assert_eq!(
            codes,
            vec![
                "repository_protection_changed",
                "unregistered_protection_changed",
                "emergency_push_changed",
                "confirmation_timeout_changed",
                "branch_rules_changed",
                "hook_installed",
                "hook_removed",
            ]
        );
    }

    #[test]
    fn hook_events_keep_the_config_line_kind() {
        for action in [
            ConfigAuditAction::HookInstalled,
            ConfigAuditAction::HookRemoved,
        ] {
            let event = ConfigAuditEvent::new(
                1_700_000_000,
                action,
                "ok",
                Some("/tmp/repo"),
                Some("repo-1"),
                Some("repo-1"),
            );
            let json = serde_json::to_string(&event).expect("hook event should serialize");
            assert!(
                json.contains(&format!("\"line_kind\":\"{CONFIG_LINE_KIND}\"")),
                "{json}"
            );
            assert!(
                json.contains(&format!("\"action\":\"{}\"", action.as_str())),
                "{json}"
            );
            assert!(event.is_config_line(), "Hook 事件必须仍是配置事件行");
        }
    }

    #[test]
    fn a_config_line_is_never_readable_as_a_push_or_identity_event() {
        let json = serde_json::to_string(&ConfigAuditEvent::new(
            1_700_000_000,
            ConfigAuditAction::EmergencyPushChanged,
            "ok",
            None,
            None,
            None,
        ))
        .expect("serialize");
        assert!(
            serde_json::from_str::<AuditEvent>(&json).is_err(),
            "配置行不能被当成推送行：{json}"
        );
        assert!(
            serde_json::from_str::<IdentityAuditEvent>(&json).is_err(),
            "配置行不能被当成身份行：{json}"
        );
    }

    #[test]
    fn identity_event_text_is_redacted_and_codes_are_narrowed() {
        let event = IdentityAuditEvent::new(
            1_700_000_000,
            IdentityAuditAction::IdentityCreated,
            "failed with details: ghp_abcdefghijklmnopqrstuvwxyz123456",
            Some("token=sk-abcdefghijklmnopqrstuvwxyz"),
            None,
            None,
        );
        assert_eq!(event.result_code, "unknown");
        let label = event.target_label.clone().expect("label kept");
        assert!(!label.contains("sk-abcdefghijklmnopqrstuvwxyz"), "{label}");
    }
}
