import type {
  AuditChannelCode,
  AuditEventCode,
  AuditResultCode,
  BindingModeCode,
  ConfigAuditActionCode,
  IdentityAuditActionCode,
  IdentityConfigStatusCode,
  IdentityStatusCode,
  RepoIdentityStatusCode,
} from "../statusCodes";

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

/**
 * 「应用配置」前的差异预览；目标层固定是仓库本地配置（`--local`）。
 *
 * 只用于让用户确认改哪个仓库、改前 / 改后值是什么；不构成任何放行依据。
 */
export interface IdentityApplyPreview {
  repositoryId: string;
  repositoryPath: string;
  expectedName: string;
  expectedEmail: string;
  currentName: string | null;
  currentEmail: string | null;
  localName: string | null;
  localEmail: string | null;
  envOverride: boolean;
  status: IdentityConfigStatusCode;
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

/** 单条配置变更事件；由桌面端写入，与推送事件共用同一个文件。 */
export interface ConfigAuditEvent {
  timestampEpochSecs: number;
  /** 与时间戳等价的 UTC 文本，由 Rust 侧格式化。 */
  timestamp: string;
  /** 动作稳定码（`repository_protection_changed` / `branch_rules_changed` 等）。 */
  action: ConfigAuditActionCode;
  /** 结果稳定码；成功为 `ok`。 */
  resultCode: string;
  /** 展示名（写入时已脱敏）；不针对某个对象时为空。 */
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
  /**
   * 配置变更事件（同样按「新 → 旧」排列）。
   *
   * 旧版后端不返回这个字段，解析时按空列表处理。
   */
  configEvents: ConfigAuditEvent[];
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
