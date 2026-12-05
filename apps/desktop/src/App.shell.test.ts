import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import { createAppHarness } from "./testing/appHarness";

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
  it("stays read-only when the desktop backend is unavailable", async () => {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");

    const app = mountApp();
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("app.desktopUnavailable"));
    expect(mocks.invoke).not.toHaveBeenCalled();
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
});
