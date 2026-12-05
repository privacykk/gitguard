import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import {
  IDENTITY,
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

const { mountApp, openView, selectValue } = createAppHarness(mocks);

describe("App", () => {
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
});
