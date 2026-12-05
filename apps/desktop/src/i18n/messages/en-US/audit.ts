import type { MessageSchema } from "../zh-CN";

const audit = {
  title: "Audit log",
  subtitle:
    "Review push confirmations written on this machine and export a redacted diagnostics summary.",
  refresh: "Refresh",
  copyDiagnostics: "Copy diagnostics",
  exportDiagnostics: "Export diagnostics",
  readOnly:
    "Without a desktop backend the audit file cannot be read and no diagnostics can be generated.",
  loadErrorBody:
    "The audit file cannot be read; it may have moved, lack permissions, or be occupied by a directory.",
  loadErrorHint:
    "Push decisions are unaffected; copy the diagnostics summary and check the audit path and permissions.",
  copyFailed:
    "This environment does not allow clipboard writes; use Export diagnostics instead.",
  copied: "Diagnostics summary copied (redacted by default).",
  exported: "Exported to {path}",
  truncated: "The audit file is large, so only the tail is read and shown.",
  stats: {
    events: "Events shown",
    eventsHint: "Newest first; only the tail is shown past the read limit.",
    skipped: "Skipped lines",
    skippedHint: "Lines that cannot be parsed are counted, never guessed.",
    retention: "Retention",
    retentionValue: "{days} days / {entries} entries",
    retentionHint: "Out-of-range events are removed after the next write.",
  },
  eventsTitle: "Push confirmation events",
  eventsHint:
    "The CLI writes push events during confirmation; the desktop app only reads them.",
  identityEventsTitle: "Identity and binding changes",
  identityEventsHint:
    "The desktop app writes these events when the configuration changes; they share one file with push events and only record what changed, never an allow decision.",
  identityEventsEmpty: "No identity or binding changes yet.",
  identityResultOk: "Succeeded",
  configEventsTitle: "Configuration changes",
  configEventsHint:
    "The desktop app writes these events after a configuration change is saved: repository switches, branch rules, the timeout and the emergency switch. They only record which setting changed, never the new value, and never justify an allow decision.",
  configEventsEmpty: "No configuration changes yet.",
  configResultOk: "Succeeded",
  emptyTitle: "No audit events yet",
  emptyBody:
    "Run a git push that requires confirmation on this machine and the request and result appear here.",
  pathTitle: "Audit file",
  pathHint:
    "Lives next to the configuration file with mode 0600 (only the current user can read or write it).",
  fields: {
    channel: "Channel",
    remote: "Remote",
    repository: "Repository",
    repositoryId: "Repository ID",
    request: "Request ID",
    refs: "Refs",
    identityTarget: "Target",
    configTarget: "Target",
  },
  results: {
    pending: "Pending",
    allowed: "Allowed",
    rejected: "Rejected",
    unknown: "Unknown result",
  },
  channels: {
    terminal: "Terminal",
    desktop: "Desktop",
    unknown: "Unknown channel",
  },
  events: {
    request_created: "Request created",
    confirmed: "Confirmed",
    cancelled: "Cancelled",
    timeout: "Timed out",
    failure: "Failed",
    unknown: "Unknown event",
  },
  identityActions: {
    identity_created: "Identity created",
    identity_updated: "Identity updated",
    identity_removed: "Identity removed",
    identity_enabled: "Identity enabled",
    identity_disabled: "Identity disabled",
    identity_denied: "Identity denied pushes",
    identity_undenied: "Identity denial lifted",
    identity_default_changed: "Default identity changed",
    identity_config_applied: "Identity configuration applied",
    repository_bound: "Repository bound",
    repository_unbound: "Repository unbound",
    unknown: "Unknown change",
  },
  configActions: {
    repository_protection_changed: "Repository protection toggled",
    unregistered_protection_changed: "Unregistered repository policy changed",
    emergency_push_changed: "Emergency switch toggled",
    confirmation_timeout_changed: "Confirmation timeout changed",
    branch_rules_changed: "Branch rules changed",
    hook_installed: "Push hook installed",
    hook_removed: "Push hook removed",
    unknown: "Unknown configuration change",
  },
  reasons: {
    confirmation_required: "Confirmation required",
    user_confirmed: "Confirmed by the user",
    user_cancelled: "Cancelled by the user",
    confirmation_timeout: "Timed out waiting for confirmation",
    terminal_unavailable: "Terminal unavailable",
    ipc_unavailable: "Desktop app unreachable",
    confirmation_failed: "Confirmation failed",
    request_mismatch: "Request mismatch",
    refs_changed: "Refs changed",
    commit_list_unavailable: "Could not list the commits to push",
    invalid_input: "Invalid input",
    io_error: "Read or write failed",
    policy_unavailable: "Policy unavailable",
    internal_error: "Internal error",
    unknown: "Unknown reason",
  },
  boundary:
    "The audit file is an ordinary local file that any local user can modify, so it is not a tamper-proof record; neither is what this page shows a substitute for Git's own push history.",
} satisfies MessageSchema["audit"];

export default audit;
