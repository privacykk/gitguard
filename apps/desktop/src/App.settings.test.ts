import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import { SETTINGS, createAppHarness } from "./testing/appHarness";

// 用 hoisted 保证 mock 工厂里引用的是同一批替身，而不是模块初始化后才创建的对象。
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  openDialog: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.openDialog }));

const { mountApp, openView, eventHandlers } = createAppHarness(mocks);

describe("App", () => {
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

  it("disables the timeout submit while the value is invalid", async () => {
    // 越界或非整数输入不得提交：判定的边界在 Rust，前端只负责不把明显非法的值送上去。
    const app = mountApp();
    await flushPromises();
    await openView(app, "settings");

    const submit = app.get("form[data-timeout-form] button[type='submit']");
    expect(submit.attributes("disabled")).toBeUndefined();

    for (const invalid of ["0", "3601", "1.5", ""]) {
      await app.get("#confirmation-timeout").setValue(invalid);
      expect(
        submit.attributes("disabled"),
        `${invalid || "空值"} 不应允许提交`,
      ).toBeDefined();
    }

    await app.get("#confirmation-timeout").setValue("60");
    expect(submit.attributes("disabled")).toBeUndefined();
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
});
