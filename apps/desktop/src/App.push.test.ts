import { flushPromises } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { i18n } from "./i18n";
import {
  confirmationRequest,
  defaultInvoke,
  pendingPushInvoke,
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

const { mountApp, openView, eventHandlers } = createAppHarness(mocks);

describe("App", () => {
  it("jumps to the approval page when a push request is pending", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    expect(app.get("#approval-title").text()).toBe(
      i18n.global.t("approval.title"),
    );
  });

  it("requires the user to type yes before confirming a push", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    expect(app.get("#push-confirmation-title").text()).toBe(
      i18n.global.t("push.title"),
    );
    expect(app.text()).toContain("Add push confirmation");

    const confirm = app.get("[data-confirm]");
    expect(confirm.attributes("disabled")).toBeDefined();

    await app.get("#confirmation-answer").setValue("y");
    expect(confirm.attributes("disabled")).toBeDefined();

    await app.get("#confirmation-answer").setValue("yes");
    expect(confirm.attributes("disabled")).toBeUndefined();

    await app.get("form[data-confirm-form]").trigger("submit");
    await flushPromises();

    // 手输文本必须透传给 Rust 再校验一次（前端校验只是第二层之上的第一层）。
    expect(mocks.invoke).toHaveBeenCalledWith("confirm_push", {
      requestId: "request-1",
      confirmationText: "yes",
    });
    expect(app.text()).toContain(i18n.global.t("push.confirmed"));
  });

  it("clears the typed answer when a different push request arrives", async () => {
    // 回归：确认面板曾复用同一个组件实例，新请求会沿用上一次输入的 yes，
    // 让「必须手输 yes」的约束被绕过。
    let current = confirmationRequest();
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_pending_push_request"
        ? Promise.resolve(current)
        : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    await app.get("#confirmation-answer").setValue("yes");
    expect(app.get("[data-confirm]").attributes("disabled")).toBeUndefined();

    current = { ...confirmationRequest(), requestId: "request-2" };
    eventHandlers.get("push-request-received")?.({ payload: current });
    await flushPromises();

    const input = app.get("#confirmation-answer").element as HTMLInputElement;
    expect(input.value).toBe("");
    expect(app.get("[data-confirm]").attributes("disabled")).toBeDefined();
  });

  it("shows a fail-closed message and no success notice when confirming fails", async () => {
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_pending_push_request"
        ? Promise.resolve(confirmationRequest())
        : command === "confirm_push"
          ? Promise.reject({ code: "request_invalid" })
          : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    await app.get("#confirmation-answer").setValue("yes");
    await app.get("form[data-confirm-form]").trigger("submit");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.request_invalid"));
    expect(app.text()).not.toContain(i18n.global.t("push.confirmed"));

    // 轮询复活同一个请求时，失败原因不能被顺手清掉（BUG-12）。
    eventHandlers.get("push-request-received")?.({ payload: confirmationRequest() });
    await flushPromises();
    expect(app.text()).toContain(i18n.global.t("errors.request_invalid"));
  });

  it("cancels the pending push without executing it", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();

    await app.get("[data-cancel]").trigger("click");
    await flushPromises();

    expect(mocks.invoke).toHaveBeenCalledWith("cancel_push", {
      requestId: "request-1",
    });
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "confirm_push",
      expect.anything(),
    );
  });

  it("keeps the error visible when cancelling fails and the request is still pending", async () => {
    // BUG-12 回归：catch 里设置错误后，同一次 tick 的轮询不能把它抹掉。
    mocks.invoke.mockImplementation((command: string) =>
      command === "get_pending_push_request"
        ? Promise.resolve(confirmationRequest())
        : command === "cancel_push"
          ? Promise.reject({ code: "no_pending_request" })
          : defaultInvoke(command),
    );

    const app = mountApp();
    await flushPromises();

    await app.get("[data-cancel]").trigger("click");
    await flushPromises();

    expect(app.text()).toContain(i18n.global.t("errors.no_pending_request"));
    // 请求仍在 pending：轮询复活它之后失败原因必须还在。
    eventHandlers.get("push-request-received")?.({ payload: confirmationRequest() });
    await flushPromises();
    expect(app.text()).toContain(i18n.global.t("errors.no_pending_request"));
    expect(app.get("#approval-title").text()).toBe(
      i18n.global.t("approval.title"),
    );
  });

  it("keeps a banner while a pending push is waiting on another page", async () => {
    mocks.invoke.mockImplementation(pendingPushInvoke);

    const app = mountApp();
    await flushPromises();
    await openView(app, "repositories");

    const banner = app.get("[data-pending-banner]");
    expect(banner.text()).toContain(i18n.global.t("approval.pendingTitle"));

    await banner.get("button").trigger("click");
    await flushPromises();

    expect(app.get("#approval-title").text()).toBe(
      i18n.global.t("approval.title"),
    );
  });
});
