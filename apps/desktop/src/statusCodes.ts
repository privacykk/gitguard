/**
 * Rust 后端返回的稳定状态码 → i18n 文案 key 的映射。
 *
 * 后端只返回这些码，绝不返回句子；未知或形状不对的值一律落到 fail-closed 文案，
 * 绝不推断成「正常」或「推送已放行」。
 */

/** `HookStatus` 的已知取值（与 Rust `gitguard-config` 保持一致）。 */
export const HOOK_STATUS_CODES = [
  "Healthy",
  "Outdated",
  "Missing",
  "Modified",
  "Conflict",
  "Unknown",
] as const;

export type HookStatusCode = (typeof HOOK_STATUS_CODES)[number];

const HOOK_STATUS_MESSAGE_KEYS: Record<HookStatusCode, string> = {
  Healthy: "hookStatus.healthy",
  Outdated: "hookStatus.outdated",
  Missing: "hookStatus.missing",
  Modified: "hookStatus.modified",
  Conflict: "hookStatus.conflict",
  Unknown: "hookStatus.unknown",
};

/** 判断 command 返回值是否属于已知的 Hook 状态码。 */
export function isHookStatusCode(value: unknown): value is HookStatusCode {
  return HOOK_STATUS_CODES.some((code) => code === value);
}

/** 把 Hook 状态码转成文案 key；未知值落到 `unknown` 文案。 */
export function toHookStatusMessageKey(value: unknown): string {
  return isHookStatusCode(value)
    ? HOOK_STATUS_MESSAGE_KEYS[value]
    : HOOK_STATUS_MESSAGE_KEYS.Unknown;
}

/** 界面展示用的色调；只影响颜色，不参与任何放行判断。 */
export type StatusTone = "success" | "warning" | "danger" | "info";

/** `IdentityStatus` 的已知取值（与 Rust `gitguard-config` 一致）。 */
export const IDENTITY_STATUS_CODES = ["active", "disabled"] as const;

export type IdentityStatusCode = (typeof IDENTITY_STATUS_CODES)[number];

const IDENTITY_STATUS_MESSAGE_KEYS: Record<IdentityStatusCode, string> = {
  active: "identityStatus.active",
  disabled: "identityStatus.disabled",
};

export function isIdentityStatusCode(
  value: unknown,
): value is IdentityStatusCode {
  return IDENTITY_STATUS_CODES.some((code) => code === value);
}

/**
 * 身份状态的文案 key。
 *
 * 未知值落到「已停用」的文案：状态不明时不能把身份展示成可用，
 * 但也不会因此把它说成已删除。
 */
export function toIdentityStatusMessageKey(value: unknown): string {
  return isIdentityStatusCode(value)
    ? IDENTITY_STATUS_MESSAGE_KEYS[value]
    : IDENTITY_STATUS_MESSAGE_KEYS.disabled;
}

/** 身份状态的色调；停用用警示色，绝不与「可用」同色。 */
export function toIdentityStatusTone(value: unknown): StatusTone {
  return value === "active" ? "success" : "warning";
}

/** `BindingMode` 的已知取值。 */
export const BINDING_MODE_CODES = ["inherit", "explicit"] as const;

export type BindingModeCode = (typeof BINDING_MODE_CODES)[number];

const BINDING_MODE_MESSAGE_KEYS: Record<BindingModeCode, string> = {
  inherit: "bindingMode.inherit",
  explicit: "bindingMode.explicit",
};

export function isBindingModeCode(value: unknown): value is BindingModeCode {
  return BINDING_MODE_CODES.some((code) => code === value);
}

/** 绑定模式的文案 key；未知值按「继承」显示（默认档位，不带具体绑定）。 */
export function toBindingModeMessageKey(value: unknown): string {
  return isBindingModeCode(value)
    ? BINDING_MODE_MESSAGE_KEYS[value]
    : BINDING_MODE_MESSAGE_KEYS.inherit;
}

/** 仓库卡片上的绑定状态（配置层，不读 Git）。 */
export const REPO_IDENTITY_STATUS_CODES = [
  "unbound",
  "inherited",
  "explicit",
  "binding_broken",
] as const;

export type RepoIdentityStatusCode =
  (typeof REPO_IDENTITY_STATUS_CODES)[number];

const REPO_IDENTITY_STATUS_MESSAGE_KEYS: Record<
  RepoIdentityStatusCode,
  string
> = {
  unbound: "repoIdentityStatus.unbound",
  inherited: "repoIdentityStatus.inherited",
  explicit: "repoIdentityStatus.explicit",
  binding_broken: "repoIdentityStatus.binding_broken",
};

export function isRepoIdentityStatusCode(
  value: unknown,
): value is RepoIdentityStatusCode {
  return REPO_IDENTITY_STATUS_CODES.some((code) => code === value);
}

/** 仓库绑定状态的文案 key；未知值按「绑定失效」展示，绝不猜成正常。 */
export function toRepoIdentityStatusMessageKey(value: unknown): string {
  return isRepoIdentityStatusCode(value)
    ? REPO_IDENTITY_STATUS_MESSAGE_KEYS[value]
    : REPO_IDENTITY_STATUS_MESSAGE_KEYS.binding_broken;
}

/** 仓库绑定状态的色调。 */
export function toRepoIdentityStatusTone(value: unknown): StatusTone {
  if (value === "binding_broken") {
    return "danger";
  }
  if (value === "explicit" || value === "inherited") {
    return "success";
  }
  // 未绑定与未知都不算错，但也不能看起来像「已配好」。用中性色。
  return "info";
}

/** 身份配置诊断的结果（预期 vs Git 实际）。 */
export const IDENTITY_CONFIG_STATUS_CODES = [
  "aligned",
  "git_config_mismatch",
  "unbound",
  "binding_broken",
  "indeterminate",
] as const;

export type IdentityConfigStatusCode =
  (typeof IDENTITY_CONFIG_STATUS_CODES)[number];

const IDENTITY_CONFIG_STATUS_MESSAGE_KEYS: Record<
  IdentityConfigStatusCode,
  string
> = {
  aligned: "identityConfigStatus.aligned",
  git_config_mismatch: "identityConfigStatus.git_config_mismatch",
  unbound: "identityConfigStatus.unbound",
  binding_broken: "identityConfigStatus.binding_broken",
  indeterminate: "identityConfigStatus.indeterminate",
};

export function isIdentityConfigStatusCode(
  value: unknown,
): value is IdentityConfigStatusCode {
  return IDENTITY_CONFIG_STATUS_CODES.some((code) => code === value);
}

/**
 * 诊断结果的文案 key。
 *
 * 未知值落到 `indeterminate`：读不懂结果时只能说「无法判断」，
 * 绝不能默认成 `aligned`（那是把诊断失败粉饰成配置正常）。
 */
export function toIdentityConfigStatusMessageKey(value: unknown): string {
  return isIdentityConfigStatusCode(value)
    ? IDENTITY_CONFIG_STATUS_MESSAGE_KEYS[value]
    : IDENTITY_CONFIG_STATUS_MESSAGE_KEYS.indeterminate;
}

/** 诊断结果的色调；只有明确的 `aligned` 用绿色。 */
export function toIdentityConfigStatusTone(value: unknown): StatusTone {
  if (value === "aligned") {
    return "success";
  }
  if (value === "binding_broken") {
    return "danger";
  }
  if (value === "unbound") {
    return "info";
  }
  return "warning";
}

/** Git 配置来源层（`ConfigScope`）。 */
export const GIT_CONFIG_SCOPE_CODES = [
  "local",
  "worktree",
  "global",
  "system",
  "command_line",
  "standard_input",
  "unknown",
] as const;

export type GitConfigScopeCode = (typeof GIT_CONFIG_SCOPE_CODES)[number];

export function isGitConfigScopeCode(
  value: unknown,
): value is GitConfigScopeCode {
  return GIT_CONFIG_SCOPE_CODES.some((code) => code === value);
}

/** 来源层的文案 key；未知来源统一说「未知来源」，不猜是哪一层。 */
export function toGitConfigScopeMessageKey(value: unknown): string {
  return isGitConfigScopeCode(value)
    ? `gitConfigScope.${String(value)}`
    : "gitConfigScope.unknown";
}

const HOOK_STATUS_TONES: Record<HookStatusCode, StatusTone> = {
  Healthy: "success",
  // 版本落后需要重新安装升级，用警示色，绝不与「正常」同色。
  Outdated: "warning",
  Missing: "info",
  Modified: "danger",
  Conflict: "danger",
  // 无法判断一律用警示色，绝不能让它看起来和「正常」一样。
  Unknown: "warning",
};

/** 把 Hook 状态码转成色调；未知值同样归入警示色。 */
export function toHookStatusTone(value: unknown): StatusTone {
  return isHookStatusCode(value)
    ? HOOK_STATUS_TONES[value]
    : HOOK_STATUS_TONES.Unknown;
}

/** 后端命令可能返回的错误码（与 `apps/desktop/src-tauri/src/lib.rs` 保持一致）。 */
export const COMMAND_ERROR_CODES = [
  "configuration_unreadable",
  "configuration_write_failed",
  "repository_not_found",
  "hook_install_failed",
  "hook_uninstall_failed",
  "cli_binary_not_found",
  "not_a_repository",
  "path_not_absolute",
  "no_pending_request",
  "request_invalid",
  "invalid_timeout",
  "ipc_unavailable",
  "internal_error",
  "audit_unreadable",
  "diagnostics_write_failed",
  "identity_invalid",
  "identity_not_found",
  "identity_in_use",
  "identity_apply_unavailable",
  "identity_apply_failed",
  "identity_apply_verification_failed",
  "branch_rule_invalid",
  "remote_sync_failed",
] as const;

export type CommandErrorCode = (typeof COMMAND_ERROR_CODES)[number];

const UNKNOWN_ERROR_MESSAGE_KEY = "errors.unknown";

/** 判断一个值是否属于已知的错误码。 */
export function isCommandErrorCode(value: unknown): value is CommandErrorCode {
  return COMMAND_ERROR_CODES.some((code) => code === value);
}

/** 从抛出的错误对象里取出稳定错误码；取不到时返回 `unknown`。 */
export function commandErrorCode(reason: unknown): string {
  if (typeof reason === "object" && reason !== null && "code" in reason) {
    const { code } = reason as { code: unknown };
    if (typeof code === "string") {
      return code;
    }
  }
  return "unknown";
}

/** 把错误码转成文案 key；未知码落到通用的 fail-closed 文案。 */
export function toCommandErrorMessageKey(value: unknown): string {
  return isCommandErrorCode(value)
    ? `errors.${value}`
    : UNKNOWN_ERROR_MESSAGE_KEY;
}

/**
 * 把错误码转成排查建议 key。
 *
 * 建议只是操作提示，不改变任何状态；未知码同样给出通用建议，
 * 不能因为“不知道该建议什么”就把失败显示成成功。
 */
export function toCommandErrorHintKey(value: unknown): string {
  return isCommandErrorCode(value)
    ? `errors.hints.${value}`
    : "errors.hints.unknown";
}

/** `AuditEventKind` 的已知取值（与 Rust `gitguard-audit` 保持一致）。 */
export const AUDIT_EVENT_CODES = [
  "request_created",
  "confirmed",
  "cancelled",
  "timeout",
  "failure",
] as const;

export type AuditEventCode = (typeof AUDIT_EVENT_CODES)[number];

/** `AuditResult` 的已知取值。 */
export const AUDIT_RESULT_CODES = ["pending", "allowed", "rejected"] as const;

export type AuditResultCode = (typeof AUDIT_RESULT_CODES)[number];

/** `AuditChannel` 的已知取值。 */
export const AUDIT_CHANNEL_CODES = ["terminal", "desktop"] as const;

export type AuditChannelCode = (typeof AUDIT_CHANNEL_CODES)[number];

/** 审计原因码；与 `gitguard_audit::reason` 一一对应。 */
export const AUDIT_REASON_CODES = [
  "confirmation_required",
  "user_confirmed",
  "user_cancelled",
  "confirmation_timeout",
  "terminal_unavailable",
  "ipc_unavailable",
  "confirmation_failed",
  "request_mismatch",
  "refs_changed",
  "commit_list_unavailable",
  "invalid_input",
  "io_error",
  "policy_unavailable",
  "internal_error",
] as const;

export type AuditReasonCode = (typeof AUDIT_REASON_CODES)[number];

export function isAuditEventCode(value: unknown): value is AuditEventCode {
  return AUDIT_EVENT_CODES.some((code) => code === value);
}

export function isAuditResultCode(value: unknown): value is AuditResultCode {
  return AUDIT_RESULT_CODES.some((code) => code === value);
}

export function isAuditChannelCode(value: unknown): value is AuditChannelCode {
  return AUDIT_CHANNEL_CODES.some((code) => code === value);
}

/** 审计事件类型的文案 key；未知值落到通用的“未知事件”。 */
export function toAuditEventMessageKey(value: unknown): string {
  return isAuditEventCode(value)
    ? `audit.events.${value}`
    : "audit.events.unknown";
}

/** 审计结果的文案 key；未知值不推断成“已放行”。 */
export function toAuditResultMessageKey(value: unknown): string {
  return isAuditResultCode(value)
    ? `audit.results.${value}`
    : "audit.results.unknown";
}

/** 审计结果的色调；只有明确的 `allowed` 才用绿色。 */
export function toAuditResultTone(value: unknown): StatusTone {
  if (value === "allowed") {
    return "success";
  }
  if (value === "rejected") {
    return "danger";
  }
  return "warning";
}

/** 确认通道的文案 key；未知通道保留为未知，不假设为桌面端。 */
export function toAuditChannelMessageKey(value: unknown): string {
  return isAuditChannelCode(value)
    ? `audit.channels.${value}`
    : "audit.channels.unknown";
}

/** 原因码的文案 key；未知原因码只显示“未知原因”，不回显原始字符串。 */
export function toAuditReasonMessageKey(value: unknown): string {
  return AUDIT_REASON_CODES.some((code) => code === value)
    ? `audit.reasons.${String(value)}`
    : "audit.reasons.unknown";
}

/**
 * 身份与仓库绑定变更事件的动作码（与 `gitguard_audit::IdentityAuditAction` 一致）。
 *
 * 这类事件只描述配置怎么变了，不参与任何放行判断。
 */
export const IDENTITY_AUDIT_ACTION_CODES = [
  "identity_created",
  "identity_updated",
  "identity_removed",
  "identity_enabled",
  "identity_disabled",
  "identity_denied",
  "identity_undenied",
  "identity_default_changed",
  "identity_config_applied",
  "repository_bound",
  "repository_unbound",
] as const;

export type IdentityAuditActionCode =
  (typeof IDENTITY_AUDIT_ACTION_CODES)[number];

export function isIdentityAuditActionCode(
  value: unknown,
): value is IdentityAuditActionCode {
  return IDENTITY_AUDIT_ACTION_CODES.some((code) => code === value);
}

/** 动作码的文案 key；未知动作不猜含义，也不能被当成“无变更”。 */
export function toIdentityAuditActionMessageKey(value: unknown): string {
  return isIdentityAuditActionCode(value)
    ? `audit.identityActions.${String(value)}`
    : "audit.identityActions.unknown";
}

/** 身份变更事件的色调：删除/停用用警示色，其余中性。 */
export function toIdentityAuditActionTone(value: unknown): StatusTone {
  if (
    value === "identity_removed" ||
    value === "identity_disabled" ||
    value === "identity_denied"
  ) {
    return "warning";
  }
  return "info";
}

/**
 * 配置变更事件的动作码（与 `gitguard_audit::ConfigAuditAction` 一致）。
 *
 * 这类事件只描述仓库开关、分支规则、超时、紧急禁用与 Hook 安装状态怎么变了，
 * 不记录具体取值，也不参与任何放行判断。
 */
export const CONFIG_AUDIT_ACTION_CODES = [
  "repository_protection_changed",
  "unregistered_protection_changed",
  "emergency_push_changed",
  "confirmation_timeout_changed",
  "branch_rules_changed",
  "hook_installed",
  "hook_removed",
] as const;

export type ConfigAuditActionCode =
  (typeof CONFIG_AUDIT_ACTION_CODES)[number];

export function isConfigAuditActionCode(
  value: unknown,
): value is ConfigAuditActionCode {
  return CONFIG_AUDIT_ACTION_CODES.some((code) => code === value);
}

/** 配置动作码的文案 key；未知动作不猜含义，也不能被当成“无变更”。 */
export function toConfigAuditActionMessageKey(value: unknown): string {
  return isConfigAuditActionCode(value)
    ? `audit.configActions.${String(value)}`
    : "audit.configActions.unknown";
}

/** 配置变更事件的色调：紧急禁用直接改变放行判定，用警示色。 */
export function toConfigAuditActionTone(value: unknown): StatusTone {
  if (value === "emergency_push_changed") {
    return "warning";
  }
  return "info";
}
