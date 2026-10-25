import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  isAuditChannelCode,
  isAuditEventCode,
  isAuditResultCode,
  isBindingModeCode,
  isIdentityAuditActionCode,
  isIdentityConfigStatusCode,
  isIdentityStatusCode,
  isRepoIdentityStatusCode,
  type AuditChannelCode,
  type AuditEventCode,
  type AuditResultCode,
  type BindingModeCode,
  type IdentityAuditActionCode,
  type IdentityConfigStatusCode,
  type IdentityStatusCode,
  type RepoIdentityStatusCode,
} from "./statusCodes";

/**
 * 与 Rust 后端之间的数据契约。
 *
 * 后端返回的都是稳定状态码与纯数据，前端负责把状态码翻译成当前语言的文案；
 * 这里对 command 的返回值做形状校验：形状不对时按「没有待确认请求」处理，
 * 绝不猜测出一个可确认的请求。
 */

/** 单条提交的展示数据。 */
export interface CommitInfo {
  sha: string;
  shortSha: string;
  author: string;
  timestamp: string;
  subject: string;
}

/**
 * ref 更新的类型，决定界面上的风险提示。
 *
 * `rewrite` 表示本次更新会丢弃远端已有的提交（`--force` / `--force-with-lease`
 * 或 refspec 里的 `+`），只用于展示风险，不参与任何放行判断。
 */
export type RefKind = "create" | "update" | "rewrite" | "delete";

/** 单个 ref 的待推送内容。 */
export interface RefPreview {
  localRef: string;
  remoteRef: string;
  kind: RefKind;
  commits: CommitInfo[];
}

/** 待用户确认的推送请求。 */
export interface PushConfirmation {
  requestId: string;
  repositoryPath: string;
  remoteName: string;
  remoteUrl: string;
  refs: RefPreview[];
  timeoutSeconds: number;
  receivedAtEpochSecs: number;
}

/** 全局设置：影响未登记仓库、紧急开关与全局禁止身份。 */
export interface GlobalSettings {
  requireConfirmationForUnregisteredRepositories: boolean;
  confirmationTimeoutSeconds: number;
  /** 紧急禁用：开启后所有 push 一律拒绝。 */
  emergencyPushDisabled: boolean;
  /** 显式禁止推送的身份 id 清单。 */
  deniedIdentityIds: string[];
  /** 全局默认提交身份 id；只作用于「继承模式」的仓库。 */
  defaultIdentityId: string | null;
}

/** 一条分支规则的展示形状：模式 + 稳定决策码（`allow`/`deny`/`confirm`）。 */
export type BranchDecisionCode = "allow" | "deny" | "confirm";

export interface BranchRule {
  pattern: string;
  decision: BranchDecisionCode;
}

/** 一条 remote 快照；URL 已由 Rust 侧脱敏。 */
export interface RemoteSnapshot {
  name: string;
  /** push URL（`git remote get-url --push`）。 */
  url: string;
  /**
   * fetch URL；与 push URL 相同时为 `null`。
   *
   * `null` 只表示「两者相同或旧记录没存过」，不能据此推断仓库没有 fetch URL。
   */
  fetchUrl: string | null;
}

/** 提交身份（committer 元数据，不是远端认证凭据）。 */
export interface Identity {
  identityId: string;
  label: string;
  name: string;
  email: string;
  /** 是否命中全局禁止清单。 */
  denied: boolean;
  /** 启用状态：`active` / `disabled`。 */
  status: IdentityStatusCode;
  /** 是否为全局默认身份。 */
  isDefault: boolean;
  /** 显式绑定到该身份的仓库数量：编辑/删除前的影响面。 */
  referencedRepoCount: number;
}

/** 单个仓库的设置；`hookStatus` 是稳定状态码，由前端翻译。 */
export interface RepositorySettings {
  repositoryId: string;
  canonicalPath: string;
  pushConfirmationEnabled: boolean;
  hookStatus: string;
  /** 绑定的提交身份 id（null 表示没有参考绑定）。 */
  boundIdentityId: string | null;
  /** 绑定模式：`inherit`（跟随全局默认）/ `explicit`（固定到某个身份）。 */
  bindingMode: BindingModeCode;
  /**
   * 配置层的绑定状态：`unbound` / `inherited` / `explicit` / `binding_broken`。
   *
   * 这里不读 Git，因此不反映「Git 实际配了什么」；那个结果只能由
   * {@link inspectIdentityConfig} 取回。
   */
  identityStatus: RepoIdentityStatusCode;
  /** 分支规则；判定在 Rust 策略层，这里只展示与编辑。 */
  branchRules: BranchRule[];
  /** remote 快照；URL 已脱敏。 */
  remotes: RemoteSnapshot[];
}

/** 设置页需要的全部数据。 */
export interface Settings {
  global: GlobalSettings;
  repositories: RepositorySettings[];
  /** 已登记的提交身份列表。 */
  identities: Identity[];
  configError: string | null;
  ipcError: string | null;
  /** 桌面端实际读写的配置文件路径；只读展示，前端不拼接也不猜测。 */
  configPath: string;
}

/** command 失败时返回的稳定错误码。 */
export class GitGuardCommandError extends Error {
  constructor(readonly code: string) {
    super(code);
    this.name = "GitGuardCommandError";
  }
}

/** 单条审计事件；审计由 CLI 写入，桌面端只读。 */
export interface AuditEvent {
  timestampEpochSecs: number;
  /** 与时间戳等价的 UTC 文本，由 Rust 侧格式化。 */
  timestamp: string;
  event: AuditEventCode;
  result: AuditResultCode;
  reasonCode: string;
  channel: AuditChannelCode;
  repositoryPath: string;
  repositoryId: string | null;
  remoteName: string;
  /** Remote URL，已由 Rust 侧隐去凭据。 */
  remoteUrl: string;
  requestId: string | null;
  refCount: number;
}

/** 单条身份 / 绑定变更事件；由桌面端写入，与推送事件共用同一个文件。 */
export interface IdentityAuditEvent {
  timestampEpochSecs: number;
  /** 与时间戳等价的 UTC 文本，由 Rust 侧格式化。 */
  timestamp: string;
  /** 动作稳定码（`identity_created` / `repository_bound` 等）。 */
  action: IdentityAuditActionCode;
  /** 结果稳定码；成功为 `ok`，失败为对应的错误码。 */
  resultCode: string;
  /** 展示名（写入时已脱敏）；不针对身份时可能为空。 */
  targetLabel: string | null;
  targetId: string | null;
  repositoryId: string | null;
}

/** 审计页需要的全部数据；事件按「新 → 旧」排列。 */
export interface AuditLog {
  path: string;
  retentionDays: number;
  maxEntries: number;
  events: AuditEvent[];
  skippedLines: number;
  truncated: boolean;
  /** 审计文件读取失败时的稳定错误码。 */
  loadError: string | null;
  configError: string | null;
  ipcError: string | null;
  /** 身份 / 绑定变更事件（同样按「新 → 旧」排列）。 */
  identityEvents: IdentityAuditEvent[];
}

/** 一组 `user.name` / `user.email` 值（预期或实际）。 */
export interface IdentityFields {
  name: string | null;
  email: string | null;
}

/** 一条 Git 配置项及其来源层。 */
export interface IdentityConfigLayer {
  key: string;
  value: string;
  /** 来源层稳定码；前端用 `gitConfigScope.*` 文案。 */
  scope: string;
}

/** 一个仓库的身份配置诊断结果（只读）。 */
export interface IdentityConfig {
  /** `aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`。 */
  status: IdentityConfigStatusCode;
  /** 配置层预期的身份；没有生效身份时为 null。 */
  expected: IdentityFields | null;
  /** Git 实际生效的身份；读取失败时为 null（此时 status 为 `indeterminate`）。 */
  actual: IdentityFields | null;
  /** 每一层配置的来源；用于说明「值从哪里来」。 */
  layers: IdentityConfigLayer[];
  /** 环境变量是否覆盖了提交身份或配置文件位置（只记存在性）。 */
  envOverride: boolean;
  /** 预期与实际不一致；等价于 `status === "git_config_mismatch"`。 */
  mismatch: boolean;
}

const REF_KINDS: readonly RefKind[] = ["create", "update", "rewrite", "delete"];
const BRANCH_DECISIONS: readonly BranchDecisionCode[] = [
  "allow",
  "deny",
  "confirm",
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function parseStringArray(value: unknown): string[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  return value.every((entry) => typeof entry === "string")
    ? (value as string[])
    : null;
}

function parseBranchRule(value: unknown): BranchRule | null {
  if (!isRecord(value) || typeof value.pattern !== "string") {
    return null;
  }
  const decision = BRANCH_DECISIONS.find((code) => code === value.decision);
  return decision === undefined ? null : { pattern: value.pattern, decision };
}

function parseRemoteSnapshot(value: unknown): RemoteSnapshot | null {
  if (!isRecord(value)) {
    return null;
  }
  const { name, url, fetchUrl } = value;
  if (typeof name !== "string" || typeof url !== "string") {
    return null;
  }
  if (!(fetchUrl === null || typeof fetchUrl === "string")) {
    return null;
  }
  return { name, url, fetchUrl: fetchUrl ?? null };
}

function parseIdentity(value: unknown): Identity | null {
  if (!isRecord(value)) {
    return null;
  }
  const { identityId, label, name, email, denied, status, isDefault } = value;
  if (
    typeof identityId !== "string" ||
    typeof label !== "string" ||
    typeof name !== "string" ||
    typeof email !== "string" ||
    typeof denied !== "boolean" ||
    !isIdentityStatusCode(status) ||
    typeof isDefault !== "boolean" ||
    typeof value.referencedRepoCount !== "number"
  ) {
    return null;
  }
  return {
    identityId,
    label,
    name,
    email,
    denied,
    status,
    isDefault,
    referencedRepoCount: value.referencedRepoCount,
  };
}

function parseRefKind(value: unknown): RefKind | null {
  return REF_KINDS.find((kind) => kind === value) ?? null;
}

function parseCommitInfo(value: unknown): CommitInfo | null {
  if (!isRecord(value)) {
    return null;
  }
  const { sha, shortSha, author, timestamp, subject } = value;
  if (
    typeof sha !== "string" ||
    typeof shortSha !== "string" ||
    typeof author !== "string" ||
    typeof timestamp !== "string" ||
    typeof subject !== "string"
  ) {
    return null;
  }
  return { sha, shortSha, author, timestamp, subject };
}

function parseRefPreview(value: unknown): RefPreview | null {
  if (!isRecord(value)) {
    return null;
  }
  const kind = parseRefKind(value.kind);
  if (
    kind === null ||
    typeof value.localRef !== "string" ||
    typeof value.remoteRef !== "string" ||
    !Array.isArray(value.commits)
  ) {
    return null;
  }

  const commits: CommitInfo[] = [];
  for (const entry of value.commits) {
    const commit = parseCommitInfo(entry);
    if (commit === null) {
      return null;
    }
    commits.push(commit);
  }

  return {
    localRef: value.localRef,
    remoteRef: value.remoteRef,
    kind,
    commits,
  };
}

/** 把 command 返回值收窄为待确认请求；形状不完整时返回 null。 */
export function parsePushConfirmation(value: unknown): PushConfirmation | null {
  if (!isRecord(value)) {
    return null;
  }
  const {
    requestId,
    repositoryPath,
    remoteName,
    remoteUrl,
    refs,
    timeoutSeconds,
    receivedAtEpochSecs,
  } = value;

  if (
    typeof requestId !== "string" ||
    typeof repositoryPath !== "string" ||
    typeof remoteName !== "string" ||
    typeof remoteUrl !== "string" ||
    typeof timeoutSeconds !== "number" ||
    typeof receivedAtEpochSecs !== "number" ||
    !Array.isArray(refs)
  ) {
    return null;
  }

  const parsedRefs: RefPreview[] = [];
  for (const entry of refs) {
    const ref = parseRefPreview(entry);
    if (ref === null) {
      return null;
    }
    parsedRefs.push(ref);
  }

  return {
    requestId,
    repositoryPath,
    remoteName,
    remoteUrl,
    refs: parsedRefs,
    timeoutSeconds,
    receivedAtEpochSecs,
  };
}

function parseSettings(value: unknown): Settings | null {
  if (!isRecord(value) || !isRecord(value.global)) {
    return null;
  }

  const {
    requireConfirmationForUnregisteredRepositories,
    confirmationTimeoutSeconds,
    emergencyPushDisabled,
    deniedIdentityIds,
    defaultIdentityId,
  } = value.global;
  if (
    typeof requireConfirmationForUnregisteredRepositories !== "boolean" ||
    typeof confirmationTimeoutSeconds !== "number" ||
    typeof emergencyPushDisabled !== "boolean" ||
    !(defaultIdentityId === null || typeof defaultIdentityId === "string") ||
    !Array.isArray(value.repositories) ||
    !Array.isArray(value.identities)
  ) {
    return null;
  }
  const parsedDenied = parseStringArray(deniedIdentityIds);
  if (parsedDenied === null) {
    return null;
  }

  const repositories: RepositorySettings[] = [];
  for (const entry of value.repositories) {
    if (!isRecord(entry)) {
      return null;
    }
    const {
      repositoryId,
      canonicalPath,
      pushConfirmationEnabled,
      hookStatus,
      boundIdentityId,
      bindingMode,
      identityStatus,
      branchRules,
      remotes,
    } = entry;
    if (
      typeof repositoryId !== "string" ||
      typeof canonicalPath !== "string" ||
      typeof pushConfirmationEnabled !== "boolean" ||
      typeof hookStatus !== "string" ||
      !(boundIdentityId === null || typeof boundIdentityId === "string") ||
      !isBindingModeCode(bindingMode) ||
      !isRepoIdentityStatusCode(identityStatus) ||
      !Array.isArray(branchRules) ||
      !Array.isArray(remotes)
    ) {
      return null;
    }
    const parsedRules: BranchRule[] = [];
    for (const rule of branchRules) {
      const parsed = parseBranchRule(rule);
      if (parsed === null) {
        return null;
      }
      parsedRules.push(parsed);
    }
    const parsedRemotes: RemoteSnapshot[] = [];
    for (const remote of remotes) {
      const parsed = parseRemoteSnapshot(remote);
      if (parsed === null) {
        return null;
      }
      parsedRemotes.push(parsed);
    }
    repositories.push({
      repositoryId,
      canonicalPath,
      pushConfirmationEnabled,
      hookStatus,
      boundIdentityId,
      bindingMode,
      identityStatus,
      branchRules: parsedRules,
      remotes: parsedRemotes,
    });
  }

  const identities: Identity[] = [];
  for (const entry of value.identities) {
    const identity = parseIdentity(entry);
    if (identity === null) {
      return null;
    }
    identities.push(identity);
  }

  if (typeof value.configPath !== "string") {
    return null;
  }

  return {
    global: {
      requireConfirmationForUnregisteredRepositories,
      confirmationTimeoutSeconds,
      emergencyPushDisabled,
      deniedIdentityIds: parsedDenied,
      defaultIdentityId: defaultIdentityId ?? null,
    },
    repositories,
    identities,
    configError:
      typeof value.configError === "string" ? value.configError : null,
    ipcError: typeof value.ipcError === "string" ? value.ipcError : null,
    configPath: value.configPath,
  };
}

function parseAuditEvent(value: unknown): AuditEvent | null {
  if (!isRecord(value)) {
    return null;
  }
  const {
    timestampEpochSecs,
    timestamp,
    reasonCode,
    repositoryPath,
    remoteName,
    remoteUrl,
    refCount,
  } = value;

  if (
    typeof timestampEpochSecs !== "number" ||
    typeof timestamp !== "string" ||
    typeof reasonCode !== "string" ||
    typeof repositoryPath !== "string" ||
    typeof remoteName !== "string" ||
    typeof remoteUrl !== "string" ||
    typeof refCount !== "number" ||
    !isAuditEventCode(value.event) ||
    !isAuditResultCode(value.result) ||
    !isAuditChannelCode(value.channel)
  ) {
    return null;
  }

  return {
    timestampEpochSecs,
    timestamp,
    event: value.event,
    result: value.result,
    reasonCode,
    channel: value.channel,
    repositoryPath,
    repositoryId:
      typeof value.repositoryId === "string" ? value.repositoryId : null,
    remoteName,
    remoteUrl,
    requestId: typeof value.requestId === "string" ? value.requestId : null,
    refCount,
  };
}

/** 把 command 返回值收窄为审计页数据；形状不完整时返回 null（不展示猜测内容）。 */
export function parseAuditLog(value: unknown): AuditLog | null {
  if (
    !isRecord(value) ||
    !Array.isArray(value.events) ||
    !Array.isArray(value.identityEvents)
  ) {
    return null;
  }
  const { path, retentionDays, maxEntries, skippedLines, truncated } = value;
  if (
    typeof path !== "string" ||
    typeof retentionDays !== "number" ||
    typeof maxEntries !== "number" ||
    typeof skippedLines !== "number" ||
    typeof truncated !== "boolean"
  ) {
    return null;
  }

  const events: AuditEvent[] = [];
  for (const entry of value.events) {
    const event = parseAuditEvent(entry);
    if (event === null) {
      return null;
    }
    events.push(event);
  }

  const identityEvents: IdentityAuditEvent[] = [];
  for (const entry of value.identityEvents) {
    const event = parseIdentityAuditEvent(entry);
    if (event === null) {
      return null;
    }
    identityEvents.push(event);
  }

  return {
    path,
    retentionDays,
    maxEntries,
    events,
    identityEvents,
    skippedLines,
    truncated,
    loadError: typeof value.loadError === "string" ? value.loadError : null,
    configError:
      typeof value.configError === "string" ? value.configError : null,
    ipcError: typeof value.ipcError === "string" ? value.ipcError : null,
  };
}

function parseIdentityAuditEvent(value: unknown): IdentityAuditEvent | null {
  if (!isRecord(value)) {
    return null;
  }
  const { timestampEpochSecs, timestamp, action, resultCode } = value;
  if (
    typeof timestampEpochSecs !== "number" ||
    typeof timestamp !== "string" ||
    !isIdentityAuditActionCode(action) ||
    typeof resultCode !== "string"
  ) {
    return null;
  }
  const optionalString = (entry: unknown): string | null =>
    typeof entry === "string" ? entry : null;
  return {
    timestampEpochSecs,
    timestamp,
    action,
    resultCode,
    targetLabel: optionalString(value.targetLabel),
    targetId: optionalString(value.targetId),
    repositoryId: optionalString(value.repositoryId),
  };
}

function parseIdentityFields(value: unknown): IdentityFields | null {
  if (!isRecord(value)) {
    return null;
  }
  const { name, email } = value;
  const read = (entry: unknown): string | null | undefined => {
    if (entry === null || entry === undefined) {
      return null;
    }
    return typeof entry === "string" ? entry : undefined;
  };
  const parsedName = read(name);
  const parsedEmail = read(email);
  // 任何一个字段是「非字符串且非空」都是形状不对，不帮它转成字符串。
  return parsedName === undefined || parsedEmail === undefined
    ? null
    : { name: parsedName, email: parsedEmail };
}

/**
 * 把 `inspect_identity_config` 的返回值收窄为诊断结果；形状不对时返回 null。
 *
 * 诊断只用于展示：拿不到形状正确的结果时宁可不显示，也不能把它当成「配置正常」。
 */
export function parseIdentityConfig(value: unknown): IdentityConfig | null {
  if (!isRecord(value) || !Array.isArray(value.layers)) {
    return null;
  }
  if (!isIdentityConfigStatusCode(value.status)) {
    return null;
  }
  if (
    typeof value.envOverride !== "boolean" ||
    typeof value.mismatch !== "boolean"
  ) {
    return null;
  }
  if (!(value.expected === null || isRecord(value.expected))) {
    return null;
  }
  if (!(value.actual === null || isRecord(value.actual))) {
    return null;
  }
  const expected =
    value.expected === null ? null : parseIdentityFields(value.expected);
  const actual =
    value.actual === null ? null : parseIdentityFields(value.actual);
  if (value.expected !== null && expected === null) {
    return null;
  }
  if (value.actual !== null && actual === null) {
    return null;
  }

  const layers: IdentityConfigLayer[] = [];
  for (const entry of value.layers) {
    if (
      !isRecord(entry) ||
      typeof entry.key !== "string" ||
      typeof entry.value !== "string" ||
      typeof entry.scope !== "string"
    ) {
      return null;
    }
    layers.push({ key: entry.key, value: entry.value, scope: entry.scope });
  }

  return {
    status: value.status,
    expected,
    actual,
    layers,
    envOverride: value.envOverride,
    mismatch: value.mismatch,
  };
}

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
 * 桌面端只把「已确认」回给 CLI，真正的推送由原始 `git push` 进程继续执行，
 * 所以这里没有推送结果可展示，成功时只返回 void。
 */
export async function confirmPush(requestId: string): Promise<void> {
  try {
    await invoke("confirm_push", { requestId });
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
