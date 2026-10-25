import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  GitGuardCommandError,
  buildDiagnostics,
  copyText,
  exportDiagnostics,
  getAuditLog,
  getPendingPush,
  getSettings,
  inspectIdentityConfig,
  listenOpenSettings,
  parseAuditLog,
  parseIdentityConfig,
  parsePushConfirmation,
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

/** 一份形状合法的待确认请求，用于验证「合法形状通过、缺字段拒绝」。 */
function validRequest() {
  return {
    requestId: "request-1",
    repositoryPath: "/tmp/example",
    remoteName: "origin",
    remoteUrl: "git@example.com:team/example.git",
    refs: [
      {
        localRef: "refs/heads/main",
        remoteRef: "refs/heads/main",
        kind: "create",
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
    receivedAtEpochSecs: 1_790_000_000,
  };
}

describe("parsePushConfirmation", () => {
  it("accepts a complete payload", () => {
    const parsed = parsePushConfirmation(validRequest());

    expect(parsed?.requestId).toBe("request-1");
    expect(parsed?.refs[0]?.kind).toBe("create");
    expect(parsed?.refs[0]?.commits[0]?.shortSha).toBe("0123456");
  });

  it("keeps the rewrite kind that flags force updates", () => {
    const request = validRequest();
    request.refs[0].kind = "rewrite";

    expect(parsePushConfirmation(request)?.refs[0]?.kind).toBe("rewrite");
  });

  it("rejects payloads that would let the UI confirm an unknown push", () => {
    const withoutRequestId = validRequest();
    delete (withoutRequestId as Record<string, unknown>).requestId;
    expect(parsePushConfirmation(withoutRequestId)).toBeNull();

    const unknownKind = validRequest();
    unknownKind.refs[0].kind = "mirror";
    expect(parsePushConfirmation(unknownKind)).toBeNull();

    const missingCommitField = validRequest();
    delete (missingCommitField.refs[0].commits[0] as Record<string, unknown>)
      .author;
    expect(parsePushConfirmation(missingCommitField)).toBeNull();

    expect(parsePushConfirmation(null)).toBeNull();
    expect(parsePushConfirmation("request")).toBeNull();
  });
});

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

  it("forwards the interface locale when rebuilding the native menu", async () => {
    mocks.invoke.mockResolvedValue(null);

    await setAppMenu("en-US");

    expect(mocks.invoke).toHaveBeenCalledWith("set_app_menu", {
      locale: "en-US",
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

/** 一份形状合法的审计页数据；字段名与 Rust 视图的 camelCase 一致。 */
function validAuditLog() {
  return {
    path: "/tmp/gitguard/audit.jsonl",
    retentionDays: 30,
    maxEntries: 2000,
    events: [
      {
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
      },
    ],
    identityEvents: [
      {
        timestampEpochSecs: 1_790_000_100,
        timestamp: "2026-09-21T14:15:00Z",
        action: "identity_created",
        resultCode: "ok",
        targetLabel: "Work",
        targetId: "id-1",
        repositoryId: null,
      },
    ],
    skippedLines: 0,
    truncated: false,
    loadError: null,
    configError: null,
    ipcError: null,
  };
}

describe("parseAuditLog", () => {
  it("accepts a complete payload and keeps already-redacted values", () => {
    const parsed = parseAuditLog(validAuditLog());

    expect(parsed?.events).toHaveLength(1);
    expect(parsed?.events[0]?.result).toBe("allowed");
    expect(parsed?.events[0]?.remoteUrl).toBe(
      "https://***@example.com/team/example.git",
    );
    expect(parsed?.retentionDays).toBe(30);
  });

  it("treats missing optional ids as absent instead of inventing them", () => {
    const payload = validAuditLog();
    delete (payload.events[0] as Record<string, unknown>).repositoryId;
    delete (payload.events[0] as Record<string, unknown>).requestId;

    const parsed = parseAuditLog(payload);

    expect(parsed?.events[0]?.repositoryId).toBeNull();
    expect(parsed?.events[0]?.requestId).toBeNull();
  });

  it("rejects unknown event, result or channel codes", () => {
    const unknownEvent = validAuditLog();
    unknownEvent.events[0].event = "pushed";
    expect(parseAuditLog(unknownEvent)).toBeNull();

    const unknownResult = validAuditLog();
    unknownResult.events[0].result = "mirrored";
    expect(parseAuditLog(unknownResult)).toBeNull();

    const unknownChannel = validAuditLog();
    unknownChannel.events[0].channel = "email";
    expect(parseAuditLog(unknownChannel)).toBeNull();

    expect(parseAuditLog(null)).toBeNull();
    expect(parseAuditLog({ path: "/tmp/audit.jsonl" })).toBeNull();
  });

  it("parses identity change events and rejects unknown action codes", () => {
    const parsed = parseAuditLog(validAuditLog());

    expect(parsed?.identityEvents).toHaveLength(1);
    expect(parsed?.identityEvents[0]?.action).toBe("identity_created");
    expect(parsed?.identityEvents[0]?.repositoryId).toBeNull();

    const unknownAction = validAuditLog();
    unknownAction.identityEvents[0].action = "identity_pushed";
    expect(parseAuditLog(unknownAction)).toBeNull();

    // 身份事件数组本身缺失也是形状不对：不能只展示推送事件就当成完整日志。
    const withoutIdentityEvents = validAuditLog();
    delete (withoutIdentityEvents as Record<string, unknown>).identityEvents;
    expect(parseAuditLog(withoutIdentityEvents)).toBeNull();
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

  it("accepts a complete diagnosis and keeps the source layers", () => {
    const parsed = parseIdentityConfig(validConfig());

    expect(parsed?.status).toBe("git_config_mismatch");
    expect(parsed?.layers[0]?.scope).toBe("local");
    expect(parsed?.mismatch).toBe(true);
  });

  it("treats a failed git read as indeterminate rather than healthy", () => {
    const unreadable = validConfig();
    unreadable.status = "indeterminate";
    unreadable.mismatch = false;
    (unreadable as Record<string, unknown>).actual = null;

    const parsed = parseIdentityConfig(unreadable);

    expect(parsed?.status).toBe("indeterminate");
    expect(parsed?.actual).toBeNull();
  });

  it("rejects unknown status codes and non-string identity fields", () => {
    const healthy = validConfig();
    healthy.status = "aligned_but_ignored";
    expect(parseIdentityConfig(healthy)).toBeNull();

    const numericName = validConfig();
    (numericName.expected as Record<string, unknown>).name = 42;
    expect(parseIdentityConfig(numericName)).toBeNull();

    const missingFlag = validConfig();
    delete (missingFlag as Record<string, unknown>).envOverride;
    expect(parseIdentityConfig(missingFlag)).toBeNull();

    expect(parseIdentityConfig(null)).toBeNull();
  });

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
