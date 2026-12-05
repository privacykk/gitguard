import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import {
  AUDIT_EVENT,
  AUDIT_LOG,
  REPOSITORY,
  defaultInvoke,
  createAppHarness,
} from "./testing/appHarness";

// 用 hoisted 保证 mock 工厂里引用的是同一批替身，而不是模块初始化后才创建的对象。
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  openDialog: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.openDialog }));

const { mountApp, openView } = createAppHarness(mocks);

describe("App", () => {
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

  it("lists configuration change events next to push and identity events", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_audit_log"
        ? Promise.resolve({
            ...AUDIT_LOG,
            configEvents: [
              {
                timestampEpochSecs: 1_790_000_300,
                timestamp: "2026-09-21T14:20:00Z",
                action: "emergency_push_changed",
                resultCode: "ok",
                targetLabel: null,
                targetId: null,
                repositoryId: null,
              },
              {
                timestampEpochSecs: 1_790_000_400,
                timestamp: "2026-09-21T14:25:00Z",
                action: "repository_protection_changed",
                resultCode: "ok",
                targetLabel: "/tmp/example",
                targetId: "repo-1",
                repositoryId: "repo-1",
              },
            ],
          })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "audit");

    expect(app.text()).toContain(i18n.global.t("audit.configEventsTitle"));
    const events = app.findAll("[data-audit-config-event]");
    expect(events).toHaveLength(2);
    expect(events[0].text()).toContain(
      i18n.global.t("audit.configActions.emergency_push_changed"),
    );
    expect(events[1].text()).toContain(
      i18n.global.t("audit.configActions.repository_protection_changed"),
    );
    expect(events[1].text()).toContain("/tmp/example");
    expect(events[1].text()).toContain(REPOSITORY.repositoryId);
  });

  it("keeps an unknown configuration audit action fail-closed", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_audit_log"
        ? Promise.resolve({
            ...AUDIT_LOG,
            configEvents: [
              {
                timestampEpochSecs: 1_790_000_300,
                timestamp: "2026-09-21T14:20:00Z",
                action: "config_teleported",
                resultCode: "ok",
                targetLabel: null,
                targetId: null,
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
    expect(app.find("[data-audit-config-event]").exists()).toBe(false);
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
});
