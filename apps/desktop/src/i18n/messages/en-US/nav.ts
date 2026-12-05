import type { MessageSchema } from "../zh-CN";

const nav = {
  dashboard: "Overview",
  identities: "Identities",
  repositories: "Repositories",
  policies: "Policies",
  approval: "Approvals",
  audit: "Audit log",
  settings: "Settings",
  pending: "Pending",
  settingsShortcut: "Open settings ({shortcut})",
  collapseSidebar: "Collapse sidebar",
  expandSidebar: "Expand sidebar",
} satisfies MessageSchema["nav"];

export default nav;
