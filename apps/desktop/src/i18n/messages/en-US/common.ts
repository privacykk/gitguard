import type { MessageSchema } from "../zh-CN";

const common = {
  enabled: "Enabled",
  disabled: "Disabled",
  planned: "Planned",
  back: "Back",
  manage: "Manage",
  none: "None",
  ok: "OK",
  error: "Error",
  unknown: "Unknown",
  loadFailed:
    "Settings have not loaded, so nothing can be changed and protection state cannot be determined.",
  count: "{count}",
  /** Separator between a label and its value: full-width colon in Chinese, colon + space in English. */
  labelSeparator: ": ",
} satisfies MessageSchema["common"];

export default common;
