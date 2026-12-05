import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import {
  REPOSITORY,
  SETTINGS,
  defaultInvoke,
  mismatchedIdentityConfig,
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

const { mountApp, openView, selectValue } = createAppHarness(mocks);

describe("App", () => {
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
      i18n.global.t("policies.identityStatusBrokenHint"),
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

  it("previews and applies the identity configuration only after confirmation", async () => {
    const bound = {
      ...REPOSITORY,
      bindingMode: "explicit",
      boundIdentityId: "id-1",
      identityStatus: "explicit",
    };
    const preview = {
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
    };
    mocks.invoke.mockImplementation((command: string) => {
      if (command === "get_settings") {
        return Promise.resolve({ ...SETTINGS, repositories: [bound] });
      }
      if (command === "preview_identity_apply") {
        return Promise.resolve(preview);
      }
      if (command === "apply_identity_config") {
        return Promise.resolve({
          ...preview,
          currentName: "Ada Lovelace",
          currentEmail: "ada@example.com",
          localName: "Ada Lovelace",
          localEmail: "ada@example.com",
          status: "aligned",
        });
      }
      return defaultInvoke(command);
    });

    const app = mountApp();
    await flushPromises();
    await openView(app, "policies");

    await app.get("[data-apply-preview]").trigger("click");
    await flushPromises();
    expect(mocks.invoke).toHaveBeenCalledWith("preview_identity_apply", {
      repositoryId: "repo-1",
    });
    expect(app.find("[data-apply-preview-panel]").exists()).toBe(true);
    // 预览阶段不得写入 Git 配置。
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "apply_identity_config",
      expect.anything(),
    );

    await app.get("[data-apply-confirm]").trigger("click");
    await flushPromises();
    expect(mocks.invoke).toHaveBeenCalledWith("apply_identity_config", {
      repositoryId: "repo-1",
    });
    expect(app.find("[data-apply-done]").exists()).toBe(true);
  });
});
