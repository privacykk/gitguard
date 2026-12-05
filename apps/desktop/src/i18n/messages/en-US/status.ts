import type { MessageSchema } from "../zh-CN";

export const hookStatus = {
  label: "Hook status",
  healthy: "Healthy",
  outdated: "Outdated (reinstall to upgrade)",
  missing: "Not installed",
  modified: "Modified",
  conflict: "Conflicts with another hook",
  unknown: "Unknown (treated as fail-closed)",
} satisfies MessageSchema["hookStatus"];

export const identityStatus = {
  active: "Enabled",
  disabled: "Disabled",
} satisfies MessageSchema["identityStatus"];

export const bindingMode = {
  inherit: "Inherit the global default",
  explicit: "Explicit binding",
} satisfies MessageSchema["bindingMode"];

export const repoIdentityStatus = {
  unbound: "No identity bound",
  inherited: "Inherits the default identity",
  explicit: "Bound explicitly",
  binding_broken: "Binding broken (identity removed or disabled)",
} satisfies MessageSchema["repoIdentityStatus"];

export const identityConfigStatus = {
  aligned: "Matches the effective git config",
  git_config_mismatch: "Differs from the effective git config",
  unbound: "No effective identity",
  binding_broken: "Binding broken (identity removed or disabled)",
  indeterminate: "Undeterminable (git config unreadable)",
} satisfies MessageSchema["identityConfigStatus"];

export const gitConfigScope = {
  local: "Repository-local config",
  worktree: "worktree config",
  global: "User global config",
  system: "System config",
  command_line: "Command line",
  standard_input: "Standard input",
  unknown: "Unknown source",
} satisfies MessageSchema["gitConfigScope"];
