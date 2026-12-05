import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  GitGuardCommandError,
  buildDiagnostics,
  confirmPush,
  copyText,
  exportDiagnostics,
  getAuditLog,
  getPendingPush,
  getSettings,
  inspectIdentityConfig,
  listenOpenSettings,
  pickRepositoryDirectory,
  setAppMenu,
} from "./api";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  openDialog: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.openDialog }));

describe("command wrappers", () => {
  beforeEach(() => {
    mocks.invoke.mockReset();
  });

  it("returns null instead of a guessed request when the payload is wrong", async () => {
    mocks.invoke.mockResolvedValue({ requestId: 42 });

    await expect(getPendingPush()).resolves.toBeNull();
  });

  it("rejects with a stable error code instead of rendering unchecked settings", async () => {
    mocks.invoke.mockResolvedValue({
      global: { requireConfirmationForUnregisteredRepositories: true },
    });

    await expect(getSettings()).rejects.toBeInstanceOf(GitGuardCommandError);
    await expect(getSettings()).rejects.toMatchObject({
      code: "internal_error",
    });
  });

  it("accepts settings that include the configuration path", async () => {
    mocks.invoke.mockResolvedValue({
      global: {
        requireConfirmationForUnregisteredRepositories: false,
        confirmationTimeoutSeconds: 180,
        emergencyPushDisabled: false,
        deniedIdentityIds: [],
        defaultIdentityId: null,
      },
      repositories: [],
      identities: [],
      configError: null,
      ipcError: null,
      configPath: "/tmp/gitguard/config.json",
    });

    await expect(getSettings()).resolves.toMatchObject({
      configPath: "/tmp/gitguard/config.json",
    });
  });

  it("rejects settings whose identity binding shape is unknown", async () => {
    // 绑定模式 / 仓库绑定状态 / push URL 都是新契约：缺字段时不能猜出一个默认值。
    const payload = (extra: Record<string, unknown>) => ({
      global: {
        requireConfirmationForUnregisteredRepositories: false,
        confirmationTimeoutSeconds: 180,
        emergencyPushDisabled: false,
        deniedIdentityIds: [],
        defaultIdentityId: null,
      },
      repositories: [
        {
          repositoryId: "repo-1",
          canonicalPath: "/tmp/example",
          pushConfirmationEnabled: true,
          hookStatus: "Healthy",
          boundIdentityId: null,
          bindingMode: "inherit",
          identityStatus: "unbound",
          branchRules: [],
          remotes: [
            {
              name: "origin",
              url: "https://example.com/a.git",
              fetchUrl: null,
            },
          ],
          ...extra,
        },
      ],
      identities: [],
      configError: null,
      ipcError: null,
      configPath: "/tmp/gitguard/config.json",
    });

    mocks.invoke.mockResolvedValue(payload({}));
    await expect(getSettings()).resolves.toMatchObject({
      repositories: [{ bindingMode: "inherit", identityStatus: "unbound" }],
    });

    // 未知绑定模式与未知绑定状态都不能回落成「已绑定 / 正常」。
    mocks.invoke.mockResolvedValue(payload({ bindingMode: "forced" }));
    await expect(getSettings()).rejects.toMatchObject({
      code: "internal_error",
    });

    mocks.invoke.mockResolvedValue(payload({ identityStatus: "aligned" }));
    await expect(getSettings()).rejects.toMatchObject({
      code: "internal_error",
    });

    mocks.invoke.mockResolvedValue(
      payload({ remotes: [{ name: "origin", url: "" }] }),
    );
    await expect(getSettings()).rejects.toMatchObject({
      code: "internal_error",
    });
  });

  it("rejects settings whose optional error code has the wrong type", async () => {
    // 键存在但不是字符串属于形状不对：不能静默当成「没有错误」。
    const settings = {
      global: {
        requireConfirmationForUnregisteredRepositories: false,
        confirmationTimeoutSeconds: 180,
        emergencyPushDisabled: false,
        deniedIdentityIds: [],
        defaultIdentityId: null,
      },
      repositories: [],
      identities: [],
      configError: 7,
      ipcError: null,
      configPath: "/tmp/gitguard/config.json",
    };

    mocks.invoke.mockResolvedValue(settings);
    await expect(getSettings()).rejects.toMatchObject({
      code: "internal_error",
    });
  });

  it("forwards the interface locale when rebuilding the native menu", async () => {
    mocks.invoke.mockResolvedValue(null);

    await setAppMenu("en-US");

    expect(mocks.invoke).toHaveBeenCalledWith("set_app_menu", {
      locale: "en-US",
    });
  });

  it("forwards the typed confirmation text to the backend", async () => {
    mocks.invoke.mockResolvedValue(null);

    await confirmPush("request-1", "yes");

    // Rust 侧还要再校验一次，前端必须把原文透传而不是只传 requestId。
    expect(mocks.invoke).toHaveBeenCalledWith("confirm_push", {
      requestId: "request-1",
      confirmationText: "yes",
    });
  });

  it("forwards the last error code when building the diagnostics summary", async () => {
    mocks.invoke.mockResolvedValue("gitguard diagnostics\n");

    await expect(buildDiagnostics("request_invalid")).resolves.toBe(
      "gitguard diagnostics\n",
    );
    expect(mocks.invoke).toHaveBeenCalledWith("build_diagnostics", {
      lastErrorCode: "request_invalid",
    });
  });

  it("returns the exported diagnostics path", async () => {
    mocks.invoke.mockResolvedValue("/tmp/gitguard/diagnostics-1.txt");

    await expect(exportDiagnostics(null)).resolves.toBe(
      "/tmp/gitguard/diagnostics-1.txt",
    );
    expect(mocks.invoke).toHaveBeenCalledWith("export_diagnostics", {
      lastErrorCode: null,
    });
  });

  it("rejects with a stable code when the audit payload is incomplete", async () => {
    mocks.invoke.mockResolvedValue({ path: "/tmp/gitguard/audit.jsonl" });

    await expect(getAuditLog()).rejects.toMatchObject({
      code: "internal_error",
    });
  });
});

describe("listenOpenSettings", () => {
  beforeEach(() => {
    mocks.listen.mockReset();
  });

  it("subscribes to the menu event and returns the unsubscribe function", async () => {
    const stop = vi.fn();
    mocks.listen.mockResolvedValue(stop);

    const result = await listenOpenSettings(() => undefined);

    expect(mocks.listen).toHaveBeenCalledWith(
      "open-settings",
      expect.any(Function),
    );
    result();
    expect(stop).toHaveBeenCalled();
  });
});

describe("pickRepositoryDirectory", () => {
  it("returns the chosen folder", async () => {
    mocks.openDialog.mockResolvedValue("/tmp/repository");

    await expect(pickRepositoryDirectory()).resolves.toBe("/tmp/repository");
    expect(mocks.openDialog).toHaveBeenCalledWith({
      directory: true,
      multiple: false,
    });
  });

  it("treats cancellation and unexpected results as no selection", async () => {
    mocks.openDialog.mockResolvedValue(null);
    await expect(pickRepositoryDirectory()).resolves.toBeNull();

    mocks.openDialog.mockResolvedValue(["/tmp/a", "/tmp/b"]);
    await expect(pickRepositoryDirectory()).resolves.toBeNull();
  });
});

describe("parseIdentityConfig", () => {
  /** 一份形状合法的诊断结果。 */
  function validConfig() {
    return {
      status: "git_config_mismatch",
      expected: { name: "Ada Lovelace", email: "ada@example.com" },
      actual: { name: "Ada", email: "ada@example.com" },
      layers: [{ key: "user.email", value: "ada@example.com", scope: "local" }],
      envOverride: false,
      mismatch: true,
    };
  }

  it("rejects the command result when its shape is not a diagnosis", async () => {
    mocks.invoke.mockReset();
    mocks.invoke.mockResolvedValue({ status: "aligned" });

    await expect(inspectIdentityConfig("repo-1")).rejects.toMatchObject({
      code: "internal_error",
    });

    mocks.invoke.mockResolvedValue(validConfig());
    await expect(inspectIdentityConfig("repo-1")).resolves.toMatchObject({
      status: "git_config_mismatch",
    });
    expect(mocks.invoke).toHaveBeenCalledWith("inspect_identity_config", {
      repositoryId: "repo-1",
    });
  });
});

describe("copyText", () => {
  afterEach(() => {
    Reflect.deleteProperty(window.navigator, "clipboard");
  });

  it("reports failure when the clipboard is unavailable", async () => {
    await expect(copyText("text")).resolves.toBe(false);
  });

  it("reports failure instead of throwing when the write is rejected", async () => {
    Object.defineProperty(window.navigator, "clipboard", {
      value: { writeText: vi.fn().mockRejectedValue(new Error("denied")) },
      configurable: true,
    });

    await expect(copyText("text")).resolves.toBe(false);
  });

  it("writes the summary when the clipboard allows it", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window.navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    await expect(copyText("gitguard diagnostics")).resolves.toBe(true);
    expect(writeText).toHaveBeenCalledWith("gitguard diagnostics");
  });
});
