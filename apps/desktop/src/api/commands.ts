import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import type { BindingModeCode, IdentityStatusCode } from "../statusCodes";
import { isRecord } from "./guards";
import { parseAuditLog } from "./parseAudit";
import {
  parseIdentity,
  parseIdentityApplyPreview,
  parseIdentityConfig,
} from "./parseIdentity";
import { parsePushConfirmation } from "./parsePush";
import { parseSettings } from "./parseSettings";
import {
  GitGuardCommandError,
  type AuditLog,
  type BranchRule,
  type Identity,
  type IdentityApplyPreview,
  type IdentityConfig,
  type PushConfirmation,
  type Settings,
} from "./shapes";

function toCommandError(reason: unknown): GitGuardCommandError {
  if (reason instanceof GitGuardCommandError) {
    return reason;
  }
  if (isRecord(reason) && typeof reason.code === "string") {
    return new GitGuardCommandError(reason.code);
  }
  return new GitGuardCommandError("unknown");
}

/** 当前是否运行在 Tauri 容器内；浏览器里直接打开 Vite 时为 false。 */
export function isDesktopAvailable(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

/** 读取当前待确认的推送请求；没有或形状不对时返回 null。 */
export async function getPendingPush(): Promise<PushConfirmation | null> {
  const value = await invoke<unknown>("get_pending_push_request");
  return parsePushConfirmation(value);
}

/**
 * 用户确认推送；失败时抛 {@link GitGuardCommandError}。
 *
 * `confirmationText` 是用户在确认框里手输的原始文本：前端按钮只负责交互，
 * Rust 侧会再校验一次 `trim` 后是否等于 `yes`，两层都通过才回 `Confirmed`。
 * 桌面端只回执给 CLI，真正的推送由原始 `git push` 进程继续执行，
 * 所以这里没有推送结果可展示，成功时只返回 void。
 */
export async function confirmPush(
  requestId: string,
  confirmationText: string,
): Promise<void> {
  try {
    await invoke("confirm_push", { requestId, confirmationText });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 用户取消推送。 */
export async function cancelPush(requestId: string): Promise<void> {
  try {
    await invoke("cancel_push", { requestId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 读取设置页数据。 */
export async function getSettings(): Promise<Settings> {
  const value = await invoke<unknown>("get_settings");
  const settings = parseSettings(value);
  if (settings === null) {
    throw new GitGuardCommandError("internal_error");
  }
  return settings;
}

/** 读取审计页数据；返回形状不对时抛 `internal_error`，不展示猜测内容。 */
export async function getAuditLog(): Promise<AuditLog> {
  const value = await invoke<unknown>("get_audit_log");
  const log = parseAuditLog(value);
  if (log === null) {
    throw new GitGuardCommandError("internal_error");
  }
  return log;
}

/**
 * 生成诊断摘要文本（已由 Rust 侧脱敏），供界面复制。
 *
 * `lastErrorCode` 只用于把用户刚遇到的报错与审计事件对上；
 * 它不是句子，后端会再按字符集收窄一次。
 */
export async function buildDiagnostics(
  lastErrorCode: string | null,
): Promise<string> {
  try {
    const value = await invoke<unknown>("build_diagnostics", { lastErrorCode });
    if (typeof value !== "string") {
      throw new GitGuardCommandError("internal_error");
    }
    return value;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 把诊断摘要导出到配置目录，返回实际路径。 */
export async function exportDiagnostics(
  lastErrorCode: string | null,
): Promise<string> {
  try {
    const value = await invoke<unknown>("export_diagnostics", {
      lastErrorCode,
    });
    if (typeof value !== "string") {
      throw new GitGuardCommandError("internal_error");
    }
    return value;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 把文本写进剪贴板；环境不允许时返回 false，由界面提示改用导出。
 *
 * 剪贴板不是安全控制：摘要已经由 Rust 侧脱敏，这里只做写入。
 */
export async function copyText(text: string): Promise<boolean> {
  const clipboard: Clipboard | undefined = globalThis.navigator?.clipboard;
  if (!clipboard) {
    return false;
  }
  try {
    await clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** 添加仓库并安装 Hook；`enabled` 是该仓库的推送保护开关初始值。 */
export async function addRepository(
  path: string,
  enabled: boolean,
): Promise<void> {
  try {
    await invoke("add_repository", { path, enabled });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 移除仓库登记并卸载它的 Hook。
 *
 * 卸载失败（例如 Hook 已被其它工具替换）时后端回 `hook_uninstall_failed`
 * 并保留登记记录：前端只展示这个码，不自行删记录，也不直接删 Hook 文件。
 */
export async function removeRepository(repositoryId: string): Promise<void> {
  try {
    await invoke("remove_repository", { repositoryId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 打开系统文件夹选择器并返回用户选中的目录。
 *
 * 取消选择（返回 null）或返回非字符串时一律当作「没有选择」，
 * 不使用上一次的输入顶替，也不猜测路径。
 */
export async function pickRepositoryDirectory(): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false });
  return typeof selected === "string" ? selected : null;
}

/** 切换仓库的推送保护开关。 */
export async function toggleProtection(
  repositoryId: string,
  enabled: boolean,
): Promise<void> {
  try {
    await invoke("toggle_repo_protection", { repositoryId, enabled });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 修改未登记的仓库是否需要推送确认。 */
export async function setUnregisteredProtection(
  enabled: boolean,
): Promise<void> {
  try {
    await invoke("set_unregistered_protection", { enabled });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 设置确认超时时间（秒）。 */
export async function setConfirmationTimeout(seconds: number): Promise<void> {
  try {
    await invoke("set_confirmation_timeout", { seconds });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 开关紧急禁用：开启后策略层拒绝所有 push。 */
export async function setEmergencyPushDisabled(
  enabled: boolean,
): Promise<void> {
  try {
    await invoke("set_emergency_push_disabled", { enabled });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 新增或更新一个提交身份；按 `identityId` 命中已有记录，为 null 时新建。
 *
 * 同一邮箱可以属于多个身份，因此只能按 id 更新。返回落盘后的身份，
 * 其中的 `referencedRepoCount` 就是本次修改的影响面。
 */
export async function saveIdentity(
  identityId: string | null,
  label: string,
  name: string,
  email: string,
): Promise<Identity> {
  try {
    const value = await invoke<unknown>("save_identity", {
      identityId,
      label,
      name,
      email,
    });
    const identity = parseIdentity(value);
    if (identity === null) {
      throw new GitGuardCommandError("internal_error");
    }
    return identity;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 删除一个提交身份（并级联清掉指向它的绑定与禁止项）。
 *
 * 被仓库显式引用、或它是全局默认身份时，后端回 `identity_in_use`；
 * 此时必须先让用户选一个 `replacementId`（批量换绑后再删）。
 */
export async function removeIdentity(
  identityId: string,
  replacementId: string | null,
): Promise<void> {
  try {
    await invoke("remove_identity", { identityId, replacementId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 启用 / 停用一个提交身份；停用默认身份会被后端拒绝。 */
export async function setIdentityStatus(
  identityId: string,
  status: IdentityStatusCode,
): Promise<void> {
  try {
    await invoke("set_identity_status", { identityId, status });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 设置（`identityId` 为 null 时取消）全局默认提交身份。 */
export async function setDefaultIdentity(
  identityId: string | null,
): Promise<void> {
  try {
    await invoke("set_default_identity", { identityId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 把身份加入/移出全局禁止清单。 */
export async function setIdentityDenied(
  identityId: string,
  denied: boolean,
): Promise<void> {
  try {
    await invoke("set_identity_denied", { identityId, denied });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 设置仓库的身份绑定（模式 + 目标）。
 *
 * `explicit` 必须带一个已登记且启用的身份；`inherit` 回到跟随全局默认。
 * 绑定只影响展示与策略匹配，不写任何 Git 配置。
 */
export async function setRepoBinding(
  repositoryId: string,
  mode: BindingModeCode,
  identityId: string | null,
): Promise<void> {
  try {
    await invoke("set_repo_binding", { repositoryId, mode, identityId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 只读诊断一个仓库的身份配置（配置层预期 vs Git 实际生效）。
 *
 * 后端不写 Git 配置、不做网络探测；返回值只用于展示，不参与任何放行判断。
 */
export async function inspectIdentityConfig(
  repositoryId: string,
): Promise<IdentityConfig> {
  try {
    const value = await invoke<unknown>("inspect_identity_config", {
      repositoryId,
    });
    const config = parseIdentityConfig(value);
    if (config === null) {
      throw new GitGuardCommandError("internal_error");
    }
    return config;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 只读预览「应用配置」：目标层 `local`、改前 / 改后值与环境变量提醒。 */
export async function previewIdentityApply(
  repositoryId: string,
): Promise<IdentityApplyPreview> {
  try {
    const value = await invoke<unknown>("preview_identity_apply", {
      repositoryId,
    });
    const preview = parseIdentityApplyPreview(value);
    if (preview === null) {
      throw new GitGuardCommandError("internal_error");
    }
    return preview;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 用户确认后把绑定身份写入仓库本地 Git 配置，并回读校验。 */
export async function applyIdentityConfig(
  repositoryId: string,
): Promise<IdentityApplyPreview> {
  try {
    const value = await invoke<unknown>("apply_identity_config", {
      repositoryId,
    });
    const preview = parseIdentityApplyPreview(value);
    if (preview === null) {
      throw new GitGuardCommandError("internal_error");
    }
    return preview;
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 整体替换某个仓库的分支规则。 */
export async function setBranchRules(
  repositoryId: string,
  rules: BranchRule[],
): Promise<void> {
  try {
    await invoke("set_branch_rules", { repositoryId, rules });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 从仓库实际 remote 刷新登记快照。 */
export async function syncRemotes(repositoryId: string): Promise<void> {
  try {
    await invoke("sync_remotes", { repositoryId });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/**
 * 让 Rust 侧按当前界面语言重建原生菜单。
 *
 * 菜单是展示层：失败只影响菜单文案，不影响任何确认或放行判断。
 */
export async function setAppMenu(locale: string): Promise<void> {
  try {
    await invoke("set_app_menu", { locale });
  } catch (reason) {
    throw toCommandError(reason);
  }
}

/** 监听原生菜单里的「设置…」；返回取消监听的函数。 */
export async function listenOpenSettings(
  handler: () => void,
): Promise<() => void> {
  const unlisten = await listen("open-settings", () => handler());
  return unlisten;
}

/**
 * 监听新的待确认请求事件。
 *
 * 返回取消监听的函数；事件负载形状不对时忽略该事件（不用它驱动确认界面）。
 */
export async function listenPushRequests(
  handler: (confirmation: PushConfirmation) => void,
): Promise<() => void> {
  const unlisten = await listen<unknown>("push-request-received", (event) => {
    const confirmation = parsePushConfirmation(event.payload);
    if (confirmation !== null) {
      handler(confirmation);
    }
  });
  return unlisten;
}
