import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { afterEach, beforeEach, vi, type Mock } from "vitest";
import App from "../App.vue";
import { elementPlus } from "../elementPlus";
import { DEFAULT_LOCALE, i18n, setLocale } from "../i18n";

/** Element Plus 的部分组件会监听 ResizeObserver；jsdom 没有实现，补一个空壳。 */
class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

/**
 * Tauri 运行时的替身。
 *
 * 各测试文件必须自己用 `vi.hoisted` 创建再交给 {@link createAppHarness}：
 * `vi.mock` 会被提升到文件顶部，只有本文件的 `vi.hoisted` 变量才保证在
 * mock 工厂执行前已经初始化。
 */
export interface TauriMocks {
  invoke: Mock;
  listen: Mock;
  openDialog: Mock;
}

export const REPOSITORY = {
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
export const IDENTITY = {
  identityId: "id-1",
  label: "Work",
  name: "Ada Lovelace",
  email: "ada@example.com",
  denied: false,
  status: "active",
  isDefault: false,
  referencedRepoCount: 0,
};

export const SETTINGS = {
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
export const AUDIT_EVENT = {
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

export const AUDIT_LOG = {
  path: "/tmp/gitguard/audit.jsonl",
  retentionDays: 30,
  maxEntries: 2000,
  events: [AUDIT_EVENT],
  identityEvents: [],
  configEvents: [],
  skippedLines: 1,
  truncated: false,
  loadError: null,
  configError: null,
  ipcError: null,
};

/** 一份「绑定身份与 Git 实际不一致」的诊断结果。 */
export function mismatchedIdentityConfig() {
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
export function confirmationRequest() {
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
export function defaultInvoke(command: string): Promise<unknown> {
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
    case "remove_repository":
    case "toggle_repo_protection":
    case "set_unregistered_protection":
    case "set_confirmation_timeout":
    case "remove_identity":
    case "set_identity_status":
    case "set_default_identity":
    case "set_repo_binding":
      return Promise.resolve(null);
    case "preview_identity_apply":
      return Promise.resolve({
        repositoryId: "repo-1",
        repositoryPath: "/tmp/example",
        expectedName: "Ada Lovelace",
        expectedEmail: "ada@example.com",
        currentName: null,
        currentEmail: null,
        localName: null,
        localEmail: null,
        envOverride: false,
        status: "git_config_mismatch",
      });
    case "apply_identity_config":
      return Promise.resolve({
        repositoryId: "repo-1",
        repositoryPath: "/tmp/example",
        expectedName: "Ada Lovelace",
        expectedEmail: "ada@example.com",
        currentName: "Ada Lovelace",
        currentEmail: "ada@example.com",
        localName: "Ada Lovelace",
        localEmail: "ada@example.com",
        envOverride: false,
        status: "aligned",
      });
    default:
      return Promise.reject(new Error(`unexpected command: ${command}`));
  }
}

/** 让某个命令返回待确认请求，其余命令保持默认行为。 */
export function pendingPushInvoke(command: string): Promise<unknown> {
  return command === "get_pending_push_request"
    ? Promise.resolve(confirmationRequest())
    : defaultInvoke(command);
}

/**
 * 为单个测试文件装配 App 挂载与 Tauri 替身。
 *
 * 返回的 `mountApp` / `openView` / `selectValue` 与文件共享的 `eventHandlers`
 * 绑定同一组 beforeEach / afterEach，用例之间互不影响。
 */
export function createAppHarness(mocks: TauriMocks) {
  /** 捕获后端推给前端的事件处理函数，便于模拟菜单与推送请求。 */
  const eventHandlers = new Map<
    string,
    (event: { payload: unknown }) => void
  >();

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

  return { mountApp, openView, selectValue, eventHandlers };
}
