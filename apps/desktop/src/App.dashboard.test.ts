import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import {
  REPOSITORY,
  SETTINGS,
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

const { mountApp } = createAppHarness(mocks);

describe("App", () => {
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

  it("reinstalls every broken hook with a single settings reload", async () => {
    // 回归：每个仓库各自触发一次「安装 + 全量重载」，N 个仓库就有 N 次重载与 busy 竞争。
    const brokenRepositories = [
      { ...REPOSITORY, repositoryId: "repo-1", hookStatus: "Outdated" },
      {
        ...REPOSITORY,
        repositoryId: "repo-2",
        canonicalPath: "/tmp/example-two",
        hookStatus: "Missing",
      },
      {
        ...REPOSITORY,
        repositoryId: "repo-3",
        canonicalPath: "/tmp/example-three",
        hookStatus: "Modified",
      },
    ];
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_settings"
        ? Promise.resolve({ ...SETTINGS, repositories: brokenRepositories })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    const settingsCallsBefore = mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_settings",
    ).length;

    await app.get("[data-reinstall-hooks]").trigger("click");
    await flushPromises();

    const installedPaths = mocks.invoke.mock.calls
      .filter(([command]) => command === "add_repository")
      .map(([, payload]) => (payload as { path: string }).path);
    expect(installedPaths).toEqual([
      "/tmp/example",
      "/tmp/example-two",
      "/tmp/example-three",
    ]);

    const settingsCallsAfter = mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_settings",
    ).length;
    expect(settingsCallsAfter - settingsCallsBefore).toBe(1);
  });
});
