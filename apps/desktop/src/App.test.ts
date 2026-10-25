import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App.vue";
import { elementPlus } from "./elementPlus";
import { DEFAULT_LOCALE, i18n, setLocale } from "./i18n";

/** Element Plus 的部分组件会监听 ResizeObserver；jsdom 没有实现，补一个空壳。 */
class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

// 用 hoisted 保证 mock 工厂里引用的是同一批替身，而不是模块初始化后才创建的对象。
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  openDialog: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.openDialog }));

const REPOSITORY = {
  repositoryId: "repo-1",
  canonicalPath: "/tmp/example",
  pushConfirmationEnabled: true,
  hookStatus: "Healthy",
  boundIdentityId: null,
  bindingMode: "inherit",
  identityStatus: "unbound",
  branchRules: [],
  remotes: [],
};

/** 一个已登记的提交身份；字段名与 Rust `IdentityView` 的 camelCase 一致。 */
const IDENTITY = {
  identityId: "id-1",
  label: "Work",
  name: "Ada Lovelace",
  email: "ada@example.com",
  denied: false,
  status: "active",
  isDefault: false,
  referencedRepoCount: 0,
};

const SETTINGS = {
  global: {
    requireConfirmationForUnregisteredRepositories: true,
    confirmationTimeoutSeconds: 180,
    emergencyPushDisabled: false,
    deniedIdentityIds: [],
    defaultIdentityId: null,
  },
  repositories: [REPOSITORY],
  identities: [IDENTITY],
  configError: null,
  ipcError: null,
  configPath: "/tmp/gitguard/config.json",
};

/** 一条已脱敏的审计事件，字段名与 Rust 视图的 camelCase 一致。 */
const AUDIT_EVENT = {
  timestampEpochSecs: 1_790_000_000,
  timestamp: "2026-09-21T14:13:20Z",
  event: "confirmed",
  result: "allowed",
  reasonCode: "user_confirmed",
  channel: "desktop",
  repositoryPath: "/tmp/example",
  repositoryId: "repo-1",
  remoteName: "origin",
  remoteUrl: "https://***@example.com/team/example.git",
  requestId: "request-1",
  refCount: 1,
};

const AUDIT_LOG = {
  path: "/tmp/gitguard/audit.jsonl",
  retentionDays: 30,
  maxEntries: 2000,
  events: [AUDIT_EVENT],
  identityEvents: [],
  skippedLines: 1,
  truncated: false,
  loadError: null,
  configError: null,
  ipcError: null,
};

/** 一份「绑定身份与 Git 实际不一致」的诊断结果。 */
function mismatchedIdentityConfig() {
  return {
    status: "git_config_mismatch",
    expected: { name: "Ada Lovelace", email: "ada@example.com" },
    actual: { name: "Ada", email: "ada@other.example" },
    layers: [{ key: "user.email", value: "ada@other.example", scope: "local" }],
    envOverride: false,
    mismatch: true,
  };
}

/** 每次调用都重新构造，避免测试之间共享可变对象。 */
function confirmationRequest() {
  return {
    requestId: "request-1",
    repositoryPath: "/tmp/example",
    remoteName: "origin",
    remoteUrl: "git@example.com:team/example.git",
    refs: [
      {
        localRef: "refs/heads/main",
        remoteRef: "refs/heads/main",
        kind: "update",
        commits: [
          {
            sha: "0123456789abcdef0123456789abcdef01234567",
            shortSha: "0123456",
            author: "Ada",
            timestamp: "2026-10-24 10:00:00 +0800",
            subject: "Add push confirmation",
          },
        ],
      },
    ],
    timeoutSeconds: 180,
    receivedAtEpochSecs: Math.floor(Date.now() / 1000),
  };
}

/** 后端命令的默认替身；单个测试按需覆盖其中一个命令。 */
function defaultInvoke(command: string): Promise<unknown> {
  switch (command) {
    case "get_pending_push_request":
      return Promise.resolve(null);
    case "get_settings":
      return Promise.resolve(SETTINGS);
    case "get_audit_log":
      return Promise.resolve(AUDIT_LOG);
    case "build_diagnostics":
      return Promise.resolve(
        "gitguard diagnostics\ngenerated_at: 2026-10-25T00:00:00Z\n",
      );
    case "export_diagnostics":
      return Promise.resolve("/tmp/gitguard/diagnostics-1.txt");
    case "confirm_push":
      return Promise.resolve(null);
    case "cancel_push":
    case "set_app_menu":
    case "add_repository":
    case "toggle_repo_protection":
    case "set_unregistered_protection":
    case "set_confirmation_timeout":
    case "remove_identity":
    case "set_identity_status":
    case "set_default_identity":
    case "set_repo_binding":
      return Promise.resolve(null);
    default:
      return Promise.reject(new Error(`unexpected command: ${command}`));
  }
}

/** 让某个命令返回待确认请求，其余命令保持默认行为。 */
function pendingPushInvoke(command: string): Promise<unknown> {
  return command === "get_pending_push_request"
    ? Promise.resolve(confirmationRequest())
    : defaultInvoke(command);
}

/** 捕获后端推给前端的事件处理函数，便于模拟菜单与推送请求。 */
const eventHandlers = new Map<string, (event: { payload: unknown }) => void>();

let wrapper: VueWrapper | null = null;

function mountApp(): VueWrapper {
  // 用与 main.ts 相同的按需注册，避免测试里跑到实际不会注册的组件。
  wrapper = mount(App, { global: { plugins: [i18n, elementPlus] } });
  return wrapper;
}

/** 通过侧边栏按钮切换页面；按钮带 data-view 便于定位，不依赖文案。 */
async function openView(app: VueWrapper, view: string): Promise<void> {
  await app.get(`[data-view="${view}"]`).trigger("click");
  await flushPromises();
}

/**
 * 驱动一个 `el-select`：只能从组件的 `update:modelValue` 事件进入。
 *
 * `findComponent(css)` 的返回类型是联合类型，拿不到 `vm`，因此在这里集中收窄。
 */
function selectValue(app: VueWrapper, hook: string, value: string): void {
  const select = app.findComponent(`[${hook}]`) as unknown as VueWrapper;
  select.vm.$emit("update:modelValue", value);
}

describe("App", () => {
  beforeEach(() => {
    // i18n 初始语言跟随系统（jsdom 为 en-US），测试前显式固定。
    setLocale(DEFAULT_LOCALE);
    // isDesktopAvailable() 通过该属性判断是否运行在 Tauri 容器内。
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {},
      configurable: true,
      writable: true,
    });
    mocks.invoke.mockReset();
    mocks.invoke.mockImplementation(defaultInvoke);
    eventHandlers.clear();
    mocks.listen.mockReset();
    mocks.listen.mockImplementation(
      (event: string, handler: (payload: { payload: unknown }) => void) => {
        eventHandlers.set(event, handler);
        return Promise.resolve(() => undefined);
      },
    );
    mocks.openDialog.mockReset();
    mocks.openDialog.mockResolvedValue(null);
    vi.stubGlobal("ResizeObserver", ResizeObserverStub);
    // 侧边栏收起状态会写入本地记忆，用例之间不能互相影响。
    localStorage.removeItem("gitguard.sidebarCollapsed");
  });

  afterEach(() => {
    wrapper?.unmount();
    wrapper = null;
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    Reflect.deleteProperty(window.navigator, "clipboard");
    vi.unstubAllGlobals();
    setLocale(DEFAULT_LOCALE);
  });

  it("opens on the dashboard with localized navigation and real counts", async () => {
    const app = mountApp();
    await flushPromises();

    expect(app.get("#dashboard-title").text()).toBe(
      i18n.global.t("dashboard.title"),
    );
    expect(app.text()).toContain(i18n.global.t("nav.repositories"));
    expect(app.text()).toContain(i18n.global.t("nav.settings"));
    expect(app.text()).toContain(i18n.global.t("dashboard.statusRunning"));
    expect(app.get('[data-view="dashboard"]').attributes("aria-current")).toBe(
      "page",
    );

    const stats = app.findAll("[data-stat]");
    expect(stats).toHaveLength(4);
    expect(stats[0].text()).toContain("1");
  });

  it("surfaces the emergency-disabled state instead of a healthy status", async () => {
    // 紧急禁用开启时所有 push 都被拒绝，总览不能继续显示绿色的「保护运行中」。
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            global: { ...SETTINGS.global, emergencyPushDisabled: true },
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("dashboard.statusEmergency"));
    expect(app.text()).not.toContain(i18n.global.t("dashboard.statusRunning"));
    expect(app.get("[data-emergency-banner]").text()).toContain(
      i18n.global.t("dashboard.emergencyHint"),
    );
  });

  it("lists protected repositories with their hook status", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    expect(app.get("#repositories-title").text()).toBe(
      i18n.global.t("repositories.title"),
    );
    expect(app.text()).toContain(REPOSITORY.canonicalPath);
    expect(app.text()).toContain(i18n.global.t("hookStatus.healthy"));
  });

  it("treats unknown hook status codes as fail-closed", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            repositories: [{ ...REPOSITORY, hookStatus: "Unrecognized" }],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    expect(app.text()).toContain(i18n.global.t("hookStatus.unknown"));
  });

  it("manages identities from the identity page", async () => {
    const app = mountApp();
    await flushPromises();

    await openView(app, "identities");
    expect(app.get("#identities-title").text()).toBe(
      i18n.global.t("identities.title"),
    );
    // 真实身份列表：展示已登记的身份，而不是「规划中」占位。
    expect(app.text()).toContain("ada@example.com");
    expect(app.find("[data-identity-form]").exists()).toBe(true);
    // 状态与引用面来自后端返回的稳定码，前端不自行推断。
    expect(app.get("[data-identity-status]").text()).toBe(
      i18n.global.t("identityStatus.active"),
    );
    expect(app.get("[data-identity-references]").text()).toBe(
      i18n.global.t("identities.unreferenced"),
    );
    expect(app.find("[data-identity-default-tag]").exists()).toBe(false);
    // 没设全局默认时，「继承模式」仓库没有生效身份，页面得说出来。
    expect(app.get("[data-identity-current-default]").text()).toContain(
      i18n.global.t("identities.noDefault"),
    );
  });

  it("creates an identity through the identity form", async () => {
    const IDENTITY = {
      identityId: "id-1",
      label: "",
      name: "Ada Lovelace",
      email: "ada@example.com",
      denied: false,
    };
    mocks.invoke.mockImplementation((command: string) =>
      command === "save_identity"
        ? Promise.resolve(IDENTITY)
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "identities");

    await app.get("#identity-name").setValue("Ada Lovelace");
    await app.get("#identity-email").setValue("ada@example.com");
    await app.get("[data-identity-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith(
      "save_identity",
      expect.objectContaining({
        identityId: null,
        name: "Ada Lovelace",
        email: "ada@example.com",
      }),
    );
  });

  it("toggles identity status and default identity from the identity page", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "identities");

    await app.get("[data-identity-toggle-status]").trigger("click");
    await flushPromises();
    expect(mocks.invoke).toHaveBeenCalledWith("set_identity_status", {
      identityId: "id-1",
      status: "disabled",
    });

    await app.get("[data-identity-default]").trigger("click");
    await flushPromises();
    expect(mocks.invoke).toHaveBeenCalledWith("set_default_identity", {
      identityId: "id-1",
    });
  });

  it("shows a disabled default identity the way the backend describes it", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            global: { ...SETTINGS.global, defaultIdentityId: "id-1" },
            identities: [
              {
                ...IDENTITY,
                status: "disabled",
                isDefault: true,
                referencedRepoCount: 3,
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "identities");

    expect(app.get("[data-identity-status]").text()).toBe(
      i18n.global.t("identityStatus.disabled"),
    );
    expect(app.get("[data-identity-default-tag]").text()).toBe(
      i18n.global.t("identities.defaultTag"),
    );
    // 已停用身份的行给出的动作必须是「启用」，不能重复发出停用请求。
    expect(app.get("[data-identity-toggle-status]").text()).toBe(
      i18n.global.t("identities.enableButton"),
    );
    expect(app.get("[data-identity-references]").text()).toBe(
      i18n.global.t("identities.referencedCount", { count: 3 }),
    );
    expect(app.get("[data-identity-current-default]").text()).toContain(
      i18n.global.t("identities.currentDefault", {
        identity: IDENTITY.label,
      }),
    );
  });

  it("refuses to delete a referenced identity until a replacement is chosen", async () => {
    const replacement = {
      ...IDENTITY,
      identityId: "id-2",
      label: "Personal",
      email: "ada@personal.example",
    };
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            identities: [{ ...IDENTITY, referencedRepoCount: 2 }, replacement],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "identities");

    await app.get("[data-identity-remove]").trigger("click");
    expect(app.get("[data-identity-replace]").text()).toContain(
      i18n.global.t("identities.replaceHint"),
    );
    expect(
      app.get("[data-identity-replace-confirm]").attributes("disabled"),
    ).toBeDefined();
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "remove_identity",
      expect.anything(),
    );

    selectValue(app, "data-identity-replace-select", "id-2");
    await flushPromises();

    await app.get("[data-identity-replace-confirm]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("remove_identity", {
      identityId: "id-1",
      replacementId: "id-2",
    });
  });

  it("treats an unknown identity status as unreadable settings", async () => {
    // 后端不会返回这种状态；真出现说明契约被破坏，整页配置都不能展示出来。
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            identities: [{ ...IDENTITY, status: "active_but_unknown" }],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.internal_error"));
    expect(app.find("[data-identity-row]").exists()).toBe(false);
  });

  it("writes binding mode and target in a single command", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    expect(app.get("[data-repo-identity-status]").text()).toBe(
      i18n.global.t("repoIdentityStatus.unbound"),
    );

    selectValue(app, "data-bind-mode", "explicit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_repo_binding", {
      repositoryId: "repo-1",
      mode: "explicit",
      identityId: "id-1",
    });

    mocks.invoke.mockClear();
    selectValue(app, "data-bind-mode", "inherit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_repo_binding", {
      repositoryId: "repo-1",
      mode: "inherit",
      identityId: null,
    });
  });

  it("warns about a broken binding instead of a healthy one", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            repositories: [
              {
                ...REPOSITORY,
                bindingMode: "explicit",
                boundIdentityId: "id-gone",
                identityStatus: "binding_broken",
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    expect(app.get("[data-repo-identity-status]").text()).toBe(
      i18n.global.t("repoIdentityStatus.binding_broken"),
    );
    expect(app.get("[data-binding-broken]").text()).toContain(
      i18n.global.t("policies.identityStatusUnknown"),
    );
  });

  it("shows identity diagnostics as read-only evidence", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "inspect_identity_config"
        ? Promise.resolve(mismatchedIdentityConfig())
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-inspect-button]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("inspect_identity_config", {
      repositoryId: "repo-1",
    });
    expect(app.get("[data-inspect-status]").text()).toBe(
      i18n.global.t("identityConfigStatus.git_config_mismatch"),
    );
    expect(app.get("[data-inspect-expected]").text()).toContain(
      "ada@example.com",
    );
    expect(app.get("[data-inspect-actual]").text()).toContain(
      "ada@other.example",
    );
    expect(app.get("[data-inspect-layers]").text()).toContain(
      i18n.global.t("gitConfigScope.local"),
    );
    expect(app.get("[data-inspect-mismatch]").text()).toContain(
      i18n.global.t("policies.mismatchHint"),
    );
    // 只读边界常驻展示，避免用户以为「检测」会代为修复 Git 配置。
    expect(app.text()).toContain(i18n.global.t("policies.inspectBoundaryHint"));
  });

  it("keeps an unreadable Git configuration as an indeterminate verdict", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "inspect_identity_config"
        ? Promise.resolve({
            status: "indeterminate",
            expected: { name: "Ada Lovelace", email: "ada@example.com" },
            actual: null,
            layers: [],
            envOverride: false,
            mismatch: false,
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-inspect-button]").trigger("click");
    await flushPromises();

    expect(app.get("[data-inspect-status]").text()).toBe(
      i18n.global.t("identityConfigStatus.indeterminate"),
    );
    // 读不到实际值时只写「无」，不编造一组 name / email。
    expect(app.get("[data-inspect-actual]").text()).toContain(
      i18n.global.t("common.none"),
    );
    expect(app.text()).toContain(i18n.global.t("policies.readFailureHint"));
    expect(app.text()).not.toContain(
      i18n.global.t("identityConfigStatus.aligned"),
    );
  });

  it("shows a malformed diagnostic payload as an error instead of a verdict", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "inspect_identity_config"
        ? Promise.resolve({ status: "aligned" })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-inspect-button]").trigger("click");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.internal_error"));
    expect(app.find("[data-inspect-status]").exists()).toBe(false);
  });

  it("separates push and fetch URLs in the remote snapshot", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            repositories: [
              {
                ...REPOSITORY,
                remotes: [
                  {
                    name: "origin",
                    url: "https://***@example.com/team/example.git",
                    fetchUrl: "https://***@example.com/mirror/example.git",
                  },
                ],
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    const row = app.get("[data-remote-row]");
    expect(row.text()).toContain("https://***@example.com/team/example.git");
    expect(row.get("[data-remote-fetch-url]").text()).toContain(
      "https://***@example.com/mirror/example.git",
    );
  });

  it("shows an empty audit page before any push is confirmed", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_audit_log"
        ? Promise.resolve({ ...AUDIT_LOG, events: [], skippedLines: 0 })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "audit");

    expect(app.get("#audit-title").text()).toBe(i18n.global.t("audit.title"));
    expect(app.text()).toContain(i18n.global.t("audit.emptyTitle"));
    expect(app.text()).toContain(AUDIT_LOG.path);
    // 审计文件不是防篡改凭证，页面必须一直说明这个边界。
    expect(app.text()).toContain(i18n.global.t("audit.boundary"));
    expect(app.findAll("[data-audit-event]")).toHaveLength(0);
  });

  it("renders audit events and copies a redacted diagnostics summary", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window.navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    const app = mountApp();
    await flushPromises();
    await openView(app, "audit");

    const events = app.findAll("[data-audit-event]");
    expect(events).toHaveLength(1);
    expect(events[0].text()).toContain(i18n.global.t("audit.events.confirmed"));
    expect(events[0].text()).toContain(
      i18n.global.t("audit.reasons.user_confirmed"),
    );
    expect(events[0].text()).toContain(i18n.global.t("audit.results.allowed"));
    expect(events[0].text()).toContain(AUDIT_EVENT.remoteUrl);

    await app.get("[data-audit-copy]").trigger("click");
    await flushPromises();

    // 诊断摘要必须由后端生成，前端只负责复制。
    expect(mocks.invoke).toHaveBeenCalledWith("build_diagnostics", {
      lastErrorCode: null,
    });
    expect(writeText).toHaveBeenCalledWith(
      expect.stringContaining("gitguard diagnostics"),
    );
    expect(app.get("[data-audit-action-notice]").text()).toContain(
      i18n.global.t("audit.copied"),
    );
  });

  it("lists identity change events next to the push events", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_audit_log"
        ? Promise.resolve({
            ...AUDIT_LOG,
            identityEvents: [
              {
                timestampEpochSecs: 1_790_000_100,
                timestamp: "2026-09-21T14:15:00Z",
                action: "identity_default_changed",
                resultCode: "ok",
                targetLabel: "Work",
                targetId: "id-1",
                repositoryId: null,
              },
              {
                timestampEpochSecs: 1_790_000_200,
                timestamp: "2026-09-21T14:16:40Z",
                action: "repository_bound",
                resultCode: "identity_not_found",
                targetLabel: "Ada Lovelace",
                targetId: "id-1",
                repositoryId: "repo-1",
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "audit");

    const events = app.findAll("[data-audit-identity-event]");
    expect(events).toHaveLength(2);
    expect(events[0].text()).toContain(
      i18n.global.t("audit.identityActions.identity_default_changed"),
    );
    expect(events[0].text()).toContain(i18n.global.t("audit.identityResultOk"));
    // 失败的身份变更请求同样落一条事件，结果码不能被洗成成功。
    expect(events[1].text()).toContain(
      i18n.global.t("audit.identityActions.repository_bound"),
    );
    expect(events[1].text()).toContain(
      i18n.global.t("errors.identity_not_found"),
    );
    expect(events[1].text()).toContain(REPOSITORY.repositoryId);
  });

  it("keeps an unknown identity audit action fail-closed", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_audit_log"
        ? Promise.resolve({
            ...AUDIT_LOG,
            identityEvents: [
              {
                timestampEpochSecs: 1_790_000_100,
                timestamp: "2026-09-21T14:15:00Z",
                action: "identity_teleported",
                resultCode: "ok",
                targetLabel: "Work",
                targetId: "id-1",
                repositoryId: null,
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "audit");

    // 未知动作码属于形状不合法，整页审计不能被部分渲染。
    expect(app.text()).toContain(i18n.global.t("errors.internal_error"));
    expect(app.find("[data-audit-identity-event]").exists()).toBe(false);
  });

  it("stays read-only when the desktop backend is unavailable", async () => {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");

    const app = mountApp();
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("app.desktopUnavailable"));
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it("jumps to the approval page when a push request is pending", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    expect(app.get("#approval-title").text()).toBe(
      i18n.global.t("approval.title"),
    );
  });

  it("requires the user to type yes before confirming a push", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    expect(app.get("#push-confirmation-title").text()).toBe(
      i18n.global.t("push.title"),
    );
    expect(app.text()).toContain("Add push confirmation");

    const confirm = app.get("[data-confirm]");
    expect(confirm.attributes("disabled")).toBeDefined();

    await app.get("#confirmation-answer").setValue("y");
    expect(confirm.attributes("disabled")).toBeDefined();

    await app.get("#confirmation-answer").setValue("yes");
    expect(confirm.attributes("disabled")).toBeUndefined();

    await app.get("form[data-confirm-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("confirm_push", {
      requestId: "request-1",
    });
    expect(app.text()).toContain(i18n.global.t("push.confirmed"));
  });

  it("clears the typed answer when a different push request arrives", async () => {
    // 回归：确认面板曾复用同一个组件实例，新请求会沿用上一次输入的 yes，
    // 让「必须手输 yes」的约束被绕过。
    let current = confirmationRequest();
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_pending_push_request"
        ? Promise.resolve(current)
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    await app.get("#confirmation-answer").setValue("yes");
    expect(app.get("[data-confirm]").attributes("disabled")).toBeUndefined();

    current = { ...confirmationRequest(), requestId: "request-2" };
    eventHandlers.get("push-request-received")?.({ payload: current });
    await flushPromises();

    const input = app.get("#confirmation-answer").element as HTMLInputElement;
    expect(input.value).toBe("");
    expect(app.get("[data-confirm]").attributes("disabled")).toBeDefined();
  });

  it("shows a fail-closed message and no success notice when confirming fails", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_pending_push_request"
        ? Promise.resolve(confirmationRequest())
        : command === "confirm_push"
          ? Promise.reject({ code: "request_invalid" })
          : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    await app.get("#confirmation-answer").setValue("yes");
    await app.get("form[data-confirm-form]").trigger("submit");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.request_invalid"));
    expect(app.text()).not.toContain(i18n.global.t("push.confirmed"));
  });

  it("cancels the pending push without executing it", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    await app.get("[data-cancel]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("cancel_push", {
      requestId: "request-1",
    });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "confirm_push",
      expect.anything(),
    );
  });

  it("keeps a banner while a pending push is waiting on another page", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    const banner = app.get("[data-pending-banner]");
    expect(banner.text()).toContain(i18n.global.t("approval.pendingTitle"));

    await banner.get("button").trigger("click");
    await flushPromises();

    expect(app.get("#approval-title").text()).toBe(
      i18n.global.t("approval.title"),
    );
  });

  it("fills the repository path from the folder picker", async () => {
    mocks.openDialog.mockResolvedValue("/tmp/picked");

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("[data-browse]").trigger("click");
    await flushPromises();

    expect(mocks.openDialog).toHaveBeenCalledWith({
      directory: true,
      multiple: false,
    });
    expect(
      (app.get("#repository-path").element as HTMLInputElement).value,
    ).toBe("/tmp/picked");
  });

  it("cancelling the folder picker keeps the current path", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("#repository-path").setValue("/tmp/typed");
    await app.get("[data-browse]").trigger("click");
    await flushPromises();

    expect(
      (app.get("#repository-path").element as HTMLInputElement).value,
    ).toBe("/tmp/typed");
  });

  it("adds a repository with the protection choice from the form", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("#repository-path").setValue("/tmp/example");
    await app.get("[data-add-protection]").trigger("click");
    await app.get("form[data-add-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("add_repository", {
      path: "/tmp/example",
      enabled: true,
    });
  });

  it("does not inherit the unregistered setting when adding a repository", async () => {
    // 回归：添加表单曾跟随全局开关，于是全局的开/关会静静改变「添加后是否受保护」。
    // 现在两者独立：全局为 true 时，添加表单仍然默认不勾选。
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    const protection = app.get("[data-add-protection]");
    expect(protection.get("input").attributes("aria-checked")).toBe("false");

    await app.get("#repository-path").setValue("/tmp/example");
    await app.get("form[data-add-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("add_repository", {
      path: "/tmp/example",
      enabled: false,
    });
  });

  it("toggles push protection from the repository switch", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    const toggle = app.get("[data-repo-switch]");
    expect(toggle.get("input").attributes("aria-checked")).toBe("true");

    await toggle.trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("toggle_repo_protection", {
      repositoryId: "repo-1",
      enabled: false,
    });
  });

  it("changes the setting for unregistered repositories", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    const toggle = app.get("[data-unregistered-switch]");
    expect(toggle.get("input").attributes("aria-checked")).toBe("true");

    await toggle.trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_unregistered_protection", {
      enabled: false,
    });
  });

  it("shows a stable fail-closed message when a command fails", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "add_repository"
        ? Promise.reject({ code: "not_a_repository" })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("#repository-path").setValue("/tmp/missing");
    await app.get("form[data-add-form]").trigger("submit");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.not_a_repository"));
  });

  it("saves the confirmation timeout as a number", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "settings");

    await app.get("#confirmation-timeout").setValue("60");
    await app.get("form[data-timeout-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_confirmation_timeout", {
      seconds: 60,
    });
  });

  it("shows the configuration file path on the settings page", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "settings");

    expect(app.text()).toContain(SETTINGS.configPath);
  });

  it("opens settings with the platform shortcut and closes it with Escape", async () => {
    const app = mountApp();
    await flushPromises();

    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: ",", metaKey: true }),
    );
    await flushPromises();

    expect(app.get("#settings-title").text()).toBe(
      i18n.global.t("settings.title"),
    );

    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await flushPromises();

    expect(app.get("#dashboard-title").text()).toBe(
      i18n.global.t("dashboard.title"),
    );
  });

  it("opens settings from the native menu event", async () => {
    const app = mountApp();
    await flushPromises();

    eventHandlers.get("open-settings")?.({ payload: null });
    await flushPromises();

    expect(app.get("#settings-title").text()).toBe(
      i18n.global.t("settings.title"),
    );
  });

  it("rebuilds the native menu when the interface language changes", async () => {
    const app = mountApp();
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_app_menu", {
      locale: "zh-CN",
    });

    await openView(app, "settings");
    await app.get("#locale-select").setValue("en-US");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_app_menu", {
      locale: "en-US",
    });
    expect(document.documentElement.lang).toBe("en-US");
    expect(app.text()).toContain("Overview");
  });

  it("collapses the sidebar into icon-only navigation and remembers it", async () => {
    const app = mountApp();
    await flushPromises();

    expect(app.get("[data-sidebar-toggle]").attributes("aria-expanded")).toBe(
      "true",
    );
    expect(app.text()).toContain(i18n.global.t("nav.identities"));

    await app.get("[data-sidebar-toggle]").trigger("click");

    expect(app.get("[data-sidebar-toggle]").attributes("aria-expanded")).toBe(
      "false",
    );
    // 收起后不再显示文案，靠 aria-label 保留可读名称。
    expect(app.text()).not.toContain(i18n.global.t("nav.identities"));
    expect(app.get('[data-view="identities"]').attributes("aria-label")).toBe(
      i18n.global.t("nav.identities"),
    );
    expect(localStorage.getItem("gitguard.sidebarCollapsed")).toBe("true");
  });

  it("restores the collapsed sidebar from local storage", async () => {
    localStorage.setItem("gitguard.sidebarCollapsed", "true");
    const app = mountApp();
    await flushPromises();

    expect(app.get("[data-sidebar-toggle]").attributes("aria-expanded")).toBe(
      "false",
    );
    expect(app.get('[data-view="dashboard"]').text()).toBe("");
    // 页面切换在收起态下仍然可用。
    await openView(app, "policies");
    expect(app.get("#policies-title").text()).toBe(
      i18n.global.t("policies.title"),
    );
  });

  it("shows unknown instead of healthy when the settings cannot be loaded", async () => {
    // 回归：设置读不出来时，总览不能同时声称「配置文件正常」「IPC 运行中」。
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.reject(new Error("settings unavailable"))
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    const dashboard = app.get("#dashboard-title").element.closest("section");
    expect(dashboard?.textContent).toContain(
      i18n.global.t("dashboard.hooksUnknown"),
    );
    expect(dashboard?.textContent).toContain(i18n.global.t("common.unknown"));
    expect(dashboard?.textContent).not.toContain(i18n.global.t("common.ok"));
    // 未知也属于「有待处理」，不能被当成「尚未启用保护」。
    expect(dashboard?.textContent).toContain(
      i18n.global.t("dashboard.statusAttention"),
    );
  });

  it("keeps the policies switch locked while the settings are unavailable", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.reject(new Error("settings unavailable"))
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    expect(app.get("[data-unregistered-switch]").classes()).toContain(
      "is-disabled",
    );
    await app.get("[data-unregistered-switch]").trigger("click");
    await flushPromises();
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "set_unregistered_protection",
      expect.anything(),
    );
  });

  it("refuses to add a repository while the settings are unavailable", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.reject(new Error("settings unavailable"))
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("#repository-path").setValue("/tmp/example");
    await app.get("form[data-add-form]").trigger("submit");
    await flushPromises();

    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "add_repository",
      expect.anything(),
    );
  });

  it("toggles the emergency switch from the policies page", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-emergency-switch]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_emergency_push_disabled", {
      enabled: true,
    });
  });

  it("saves branch rules for a repository from the policies page", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve(SETTINGS)
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-branch-add]").trigger("click");
    await app.get("[data-branch-pattern]").setValue("release/**");
    await app.get("[data-branch-save]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_branch_rules", {
      repositoryId: "repo-1",
      rules: [{ pattern: "release/**", decision: "confirm" }],
    });
  });

  it("denies an identity from the policies page", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-deny-switch]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("set_identity_denied", {
      identityId: "id-1",
      denied: true,
    });
  });

  it("reinstalls broken hooks directly from the dashboard", async () => {
    // 总览页 Hook 有问题时，用户应能直接在首页重新安装，不必跳到仓库管理。
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({
            ...SETTINGS,
            repositories: [{ ...REPOSITORY, hookStatus: "Outdated" }],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    // 总览页应显示重新安装按钮。
    const button = app.get("[data-reinstall-hooks]");
    expect(button.text()).toContain(
      i18n.global.t("dashboard.hooksAction"),
    );

    await button.trigger("click");
    await flushPromises();

    // 点击后应直接调用 add_repository 重新安装 Hook，不需要跳页。
    expect(mocks.invoke).toHaveBeenCalledWith("add_repository", {
      path: REPOSITORY.canonicalPath,
      enabled: REPOSITORY.pushConfirmationEnabled,
    });
  });
});
