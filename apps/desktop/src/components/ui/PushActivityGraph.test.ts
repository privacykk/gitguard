import { mount, type DOMWrapper, type VueWrapper } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import type { AuditEvent } from "../../api";
import type { AuditResultCode } from "../../statusCodes";
import { DEFAULT_LOCALE, i18n, setLocale } from "../../i18n";
import PushActivityGraph from "./PushActivityGraph.vue";

const DAY_SECONDS = 86_400;

setLocale(DEFAULT_LOCALE);

/** 当天 00:00 UTC 的 epoch 秒；活动图按 UTC 天分档，测试也按 UTC 造数据。 */
function todayEpochSeconds(): number {
  const now = new Date();
  return Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()) / 1000;
}

function eventDaysAgo(days: number, result: AuditResultCode): AuditEvent {
  const epochSecs = todayEpochSeconds() - days * DAY_SECONDS;
  return {
    timestampEpochSecs: epochSecs,
    timestamp: new Date(epochSecs * 1000).toISOString(),
    event: "confirmed",
    result,
    reasonCode: "user_confirmed",
    channel: "desktop",
    repositoryPath: "/tmp/example",
    repositoryId: "repo-1",
    remoteName: "origin",
    remoteUrl: "https://***@example.com/team/example.git",
    requestId: "request-1",
    refCount: 1,
  };
}

function mountGraph(events: AuditEvent[]): VueWrapper {
  return mount(PushActivityGraph, {
    // 4 周窗口足够覆盖下面用到的第 1-11 天。
    props: { events, weeks: 4 },
    global: { plugins: [i18n] },
  });
}

/**
 * 找出「当天共 N 次推送」的那个格子。
 *
 * 格子的 `title` 形如 `<日期>: <总数> 次推送 (<放行> 放行 / <拒绝> 拒绝)`；
 * 测试用互不相同的总数定位，避免依赖日期文案。
 */
function cellForTotal(
  wrapper: VueWrapper,
  total: number,
): DOMWrapper<Element> | undefined {
  const needle = ` ${total} ${i18n.global.t("dashboard.activityEvents")}`;
  return wrapper
    .findAll("[title]")
    .find((node) => (node.attributes("title") ?? "").includes(needle));
}

describe("PushActivityGraph", () => {
  it("把同一天的多条事件聚合成一个格子", () => {
    const wrapper = mountGraph([
      eventDaysAgo(3, "allowed"),
      eventDaysAgo(3, "allowed"),
      eventDaysAgo(3, "rejected"),
    ]);

    expect(wrapper.findAll("[title]")).toHaveLength(4 * 7);
    expect(
      cellForTotal(wrapper, 3),
      "同一天的三条事件应聚合成一个总数为 3 的格子",
    ).toBeDefined();
  });

  it("按当天次数分档，1 次与 3 次不再是同一个颜色", () => {
    const wrapper = mountGraph([
      eventDaysAgo(1, "allowed"),
      eventDaysAgo(2, "allowed"),
      eventDaysAgo(2, "allowed"),
      eventDaysAgo(4, "allowed"),
      eventDaysAgo(4, "allowed"),
      eventDaysAgo(4, "allowed"),
      eventDaysAgo(4, "allowed"),
      ...Array.from({ length: 7 }, () => eventDaysAgo(6, "allowed")),
    ]);

    expect(cellForTotal(wrapper, 1)?.classes()).toContain("bg-success-100");
    expect(cellForTotal(wrapper, 2)?.classes()).toContain("bg-success-200");
    expect(cellForTotal(wrapper, 4)?.classes()).toContain("bg-success-600/70");
    expect(cellForTotal(wrapper, 7)?.classes()).toContain("bg-success-600");
  });

  it("拒绝占多数时用拒绝色档，而不是放行色", () => {
    const wrapper = mountGraph([
      eventDaysAgo(5, "rejected"),
      eventDaysAgo(5, "rejected"),
      eventDaysAgo(5, "allowed"),
    ]);

    const cell = cellForTotal(wrapper, 3);
    expect(cell?.classes()).toContain("bg-danger-200");
    expect(cell?.classes()).not.toContain("bg-success-200");
  });

  it("窗口外的历史事件不进入网格", () => {
    const wrapper = mountGraph([eventDaysAgo(60, "allowed")]);

    const bucketed = wrapper
      .findAll("[title]")
      .filter((node) =>
        (node.attributes("title") ?? "").includes(
          i18n.global.t("dashboard.activityEvents"),
        ),
      );

    expect(bucketed).toHaveLength(0);
  });
});