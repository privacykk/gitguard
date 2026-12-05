/**
 * 总览页子组件与视图之间共享的展示类型。
 *
 * 这些类型只描述「怎么展示」：保护状态的取值、健康项与 Hook 汇总的文案 + 色调。
 * 任何放行判断都在 Rust 侧，这里不携带决策信息。
 */
import type { StatusTone } from "../../statusCodes";

/** 保护状态的五种取值；决定 Hero 的色调、图标与文案键。 */
export type DashboardStatusTone =
  | "readonly"
  | "blocked"
  | "attention"
  | "running"
  | "idle";

/** 健康项：一行状态文案 + 徽标 + 色调。 */
export interface DashboardHealthItem {
  text: string;
  badge: string;
  tone: StatusTone;
}

/** Hook 安装情况的一句话汇总。 */
export interface DashboardHookSummary {
  text: string;
  tone: StatusTone;
}