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

const { mountApp, openView } = createAppHarness(mocks);

describe("App", () => {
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
});

describe("repository removal", () => {
  it("asks for confirmation before removing a repository", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    // 点「移除」只是展开确认块，不发送任何命令。
    expect(app.find("[data-repo-remove-confirm]").exists()).toBe(false);
    await app.get("[data-repo-remove]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "remove_repository",
      expect.anything(),
    );
    expect(app.get("[data-repo-remove-confirm]").text()).toContain(
      REPOSITORY.canonicalPath,
    );
  });

  it("removes the repository after the inline confirmation and refreshes settings", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    const settingsCallsBefore = mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_settings",
    ).length;

    await app.get("[data-repo-remove]").trigger("click");
    await app.get("[data-repo-remove-confirm-button]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("remove_repository", {
      repositoryId: "repo-1",
    });
    const settingsCallsAfter = mocks.invoke.mock.calls.filter(
      ([command]) => command === "get_settings",
    ).length;
    expect(settingsCallsAfter).toBeGreaterThan(settingsCallsBefore);
  });

  it("cancels the inline confirmation without sending a command", async () => {
    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("[data-repo-remove]").trigger("click");
    await app.get("[data-repo-remove-cancel]").trigger("click");
    await flushPromises();

    expect(app.find("[data-repo-remove-confirm]").exists()).toBe(false);
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "remove_repository",
      expect.anything(),
    );
  });

  it("shows the stable uninstall error and keeps the row when the hook cannot be removed", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "remove_repository"
        ? Promise.reject({ code: "hook_uninstall_failed" })
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    await app.get("[data-repo-remove]").trigger("click");
    await app.get("[data-repo-remove-confirm-button]").trigger("click");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.hook_uninstall_failed"));
    // 失败时不得自行把这一行从列表里去掉：真实状态始终来自 Rust 返回的配置。
    expect(app.text()).toContain(REPOSITORY.canonicalPath);
  });
});
