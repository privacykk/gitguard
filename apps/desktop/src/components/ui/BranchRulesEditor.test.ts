import { mount } from "@vue/test-utils";
import { beforeEach, describe, expect, it } from "vitest";
import BranchRulesEditor from "./BranchRulesEditor.vue";
import { elementPlus } from "../../elementPlus";
import { DEFAULT_LOCALE, i18n, setLocale } from "../../i18n";

/** Element Plus 的部分组件会监听 ResizeObserver；jsdom 没有实现，补一个空壳。 */
class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

beforeEach(() => {
  globalThis.ResizeObserver = ResizeObserverStub;
  setLocale(DEFAULT_LOCALE);
});

function mountEditor(rules: { pattern: string; decision: string }[], busy = false) {
  return mount(BranchRulesEditor, {
    props: { rules: rules as never, busy },
    global: { plugins: [i18n, elementPlus] },
  });
}

describe("BranchRulesEditor", () => {
  it("按 allow → deny → confirm 循环切换决策", async () => {
    const wrapper = mountEditor([{ pattern: "main", decision: "allow" }]);
    const decisionButton = wrapper.get("[data-branch-decision]");

    const label = (): string => decisionButton.text();

    expect(label()).toBe(i18n.global.t("policies.decisionAllow"));

    await decisionButton.trigger("click");
    expect(label()).toBe(i18n.global.t("policies.decisionDeny"));

    await decisionButton.trigger("click");
    expect(label()).toBe(i18n.global.t("policies.decisionConfirm"));

    await decisionButton.trigger("click");
    expect(label()).toBe(i18n.global.t("policies.decisionAllow"));
  });

  it("保存时提交循环后的决策", async () => {
    const wrapper = mountEditor([{ pattern: "release/*", decision: "allow" }]);
    await wrapper.get("[data-branch-decision]").trigger("click");
    await wrapper.get("[data-branch-save]").trigger("click");

    expect(wrapper.emitted("save")).toEqual([
      [[{ pattern: "release/*", decision: "deny" }]],
    ]);
  });

  it("删除规则后按剩余规则保存", async () => {
    const wrapper = mountEditor([
      { pattern: "main", decision: "deny" },
      { pattern: "feature/*", decision: "allow" },
    ]);
    expect(wrapper.findAll("[data-branch-rule-row]")).toHaveLength(2);

    await wrapper.findAll("[data-branch-remove]")[0]!.trigger("click");
    expect(wrapper.findAll("[data-branch-rule-row]")).toHaveLength(1);

    await wrapper.get("[data-branch-save]").trigger("click");
    expect(wrapper.emitted("save")).toEqual([
      [[{ pattern: "feature/*", decision: "allow" }]],
    ]);
  });

  it("没有改动时保存按钮不可用，也不会提交", async () => {
    const wrapper = mountEditor([{ pattern: "main", decision: "allow" }]);
    expect(wrapper.get("[data-branch-save]").attributes("disabled")).toBeDefined();

    await wrapper.get("[data-branch-save]").trigger("click");
    expect(wrapper.emitted("save")).toBeUndefined();
  });

  it("保存时跳过模式为空的草稿规则，并去掉首尾空白", async () => {
    const wrapper = mountEditor([{ pattern: "main", decision: "allow" }]);
    await wrapper.get("[data-branch-add]").trigger("click");
    await wrapper.get("[data-branch-save]").trigger("click");

    // 新增的空规则不合法，被过滤掉，只剩原有规则。
    expect(wrapper.emitted("save")).toEqual([
      [[{ pattern: "main", decision: "allow" }]],
    ]);

    await wrapper.findAll("[data-branch-pattern]")[1]!.setValue("  hotfix/*  ");
    await wrapper.get("[data-branch-save]").trigger("click");

    expect(wrapper.emitted("save")).toEqual([
      [[{ pattern: "main", decision: "allow" }]],
      [
        [
          { pattern: "main", decision: "allow" },
          { pattern: "hotfix/*", decision: "confirm" },
        ],
      ],
    ]);
  });

  it("busy 时输入与保存都不可用", async () => {
    const wrapper = mountEditor([{ pattern: "main", decision: "allow" }], true);

    expect(wrapper.get("[data-branch-save]").attributes("disabled")).toBeDefined();
    expect(wrapper.get("[data-branch-remove]").attributes("disabled")).toBeDefined();
    expect(wrapper.get("[data-branch-pattern]").attributes("disabled")).toBeDefined();
  });
});