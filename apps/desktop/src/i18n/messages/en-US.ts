import type { MessageSchema } from "./zh-CN";

const enUS = {
  app: {
    title: "GitGuard",
    subtitle: "Local-first Git push protection",
    desktopUnavailable:
      "No desktop backend detected: this page is read-only and pushes are still rejected (fail-closed).",
    productStage: "Push confirmation MVP",
  },
  nav: {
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
  },
  common: {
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
  },
  hookStatus: {
    label: "Hook status",
    healthy: "Healthy",
    outdated: "Outdated (reinstall to upgrade)",
    missing: "Not installed",
    modified: "Modified",
    conflict: "Conflicts with another hook",
    unknown: "Unknown (treated as fail-closed)",
  },
  identityStatus: {
    active: "Enabled",
    disabled: "Disabled",
  },
  bindingMode: {
    inherit: "Inherit the global default",
    explicit: "Explicit binding",
  },
  repoIdentityStatus: {
    unbound: "No identity bound",
    inherited: "Inherits the default identity",
    explicit: "Bound explicitly",
    binding_broken: "Binding broken (identity removed or disabled)",
  },
  identityConfigStatus: {
    aligned: "Matches the effective git config",
    git_config_mismatch: "Differs from the effective git config",
    unbound: "No effective identity",
    binding_broken: "Binding broken (identity removed or disabled)",
    indeterminate: "Undeterminable (git config unreadable)",
  },
  gitConfigScope: {
    local: "Repository-local config",
    worktree: "worktree config",
    global: "User global config",
    system: "System config",
    command_line: "Command line",
    standard_input: "Standard input",
    unknown: "Unknown source",
  },
  dashboard: {
    title: "Overview",
    subtitle:
      "See the protection scope, hook status and pending requests at a glance.",
    statusRunning: "Protection is running",
    statusAttention: "Issues need attention",
    statusIdle: "No push protection is enabled yet",
    statusReadOnly: "Read-only",
    statusEmergency: "Pushes are emergency-disabled",
    emergencyHint:
      "“Temporarily disable all pushes” is on, so every push is rejected; turn it off on the Policies page.",
    stats: {
      repositories: "Registered repositories",
      protectedRepositories: "Protection enabled",
      pending: "Pending requests",
      unregistered: "Unregistered repos",
    },
    pendingOne: "A push request is waiting for confirmation",
    pendingNone: "No pending requests right now",
    attentionHintHook: "{count} repositories need their push-interception script reinstalled or upgraded",
    attentionHintConfig: "The configuration file or desktop IPC is broken; pushes will be rejected",
    attentionHintGeneric: "Check the runtime status below for details",
    healthTitle: "Runtime status",
    configHealthy: "The configuration file is readable",
    configError: "The configuration file cannot be read",
    configUnknown: "The configuration file state is unknown",
    ipcHealthy: "The desktop IPC service is running",
    ipcError: "The desktop IPC service is not running",
    ipcUnknown: "The desktop IPC service state is unknown",
    hooksTitle: "Push-interception scripts",
    hooksHint: "Scripts that intercept git push before it runs, letting you confirm before the push continues; pushes are rejected when a script is broken.",
    hooksAction: "Reinstall all",
    hooksActionHint: "Re-writes the push-interception scripts; repository switches and settings are not affected.",
    hooksHealthy: "Every repository's push-interception script is healthy",
    hooksIssues: "{count} repositories need their script reinstalled or upgraded",
    hooksUnknown: "Settings are not loaded, so script status cannot be determined",
    hooksEmpty: "No repositories yet; a script is installed when you add one.",
    repositoriesTitle: "Registered repositories",
    reviewPolicies: "Review policies",
    reviewApproval: "See the approval flow",
    readOnlyHint:
      "No desktop backend is available, so nothing on this page can be changed.",
    activityTitle: "Push activity",
    activityHint:
      "Push confirmations over the last 6 months. Each cell represents one day; darker shades mean more events.",
    viewAudit: "View audit log",
    activityEvents: "pushes",
    activityNoEvents: "No pushes",
    activityAllowedShort: "allowed",
    activityRejectedShort: "rejected",
    activityLess: "Less",
    activityMore: "More",
    activityAllowed: "{count} allowed",
    activityRejected: "{count} rejected",
    activityWeekdayMon: "Mon",
    activityWeekdayWed: "Wed",
    activityWeekdayFri: "Fri",
  },
  identities: {
    title: "Identities",
    subtitle:
      "Register committer identities used to match pushed commits, and the boundary with remote authentication.",
    listTitle: "Registered identities",
    empty: "No identities registered yet.",
    addTitle: "Add an identity",
    editTitle: "Edit an identity",
    labelLabel: "Display name (optional)",
    labelPlaceholder: "e.g. Work email",
    nameLabel: "Git user name (user.name)",
    namePlaceholder: "e.g. Jane Doe",
    emailLabel: "Commit email (user.email)",
    emailPlaceholder: "name at example.com",
    createButton: "Add identity",
    saveButton: "Save changes",
    saving: "Saving…",
    cancelButton: "Cancel editing",
    deleteButton: "Delete",
    editButton: "Edit",
    deniedTag: "Push denied",
    allowedTag: "Push allowed",
    denyLabel: "Deny pushes for this identity",
    defaultTag: "Global default",
    setDefaultButton: "Set as default",
    unsetDefaultButton: "Clear default",
    enableButton: "Enable",
    disableButton: "Disable",
    referencedCount: "Explicitly bound by {count} repositories",
    unreferenced: "Not explicitly bound by any repository",
    defaultHint:
      "The default identity only affects repositories in inherit mode; changing it never rewrites any repository's binding or git config.",
    disableHint:
      "A disabled identity can no longer be bound by new repositories, and repositories already bound to it show as broken; reassign the default before disabling it.",
    editImpactHint:
      "This change affects {count} repositories explicitly bound to this identity (only the registry changes; no git config is written).",
    currentDefault: "Current global default identity: {identity}.",
    noDefault:
      "No global default identity yet, so repositories in inherit mode have no effective identity.",
    replaceTitle: "This identity is still referenced",
    replaceHint:
      "Repositories are bound to it, or it is the global default. Pick an identity to take over those bindings and retry, or unbind the repositories first.",
    replaceLabel: "Identity taking over the bindings",
    replacePlaceholder: "Pick an enabled identity",
    replaceNoCandidate:
      "No enabled identity can take over; add one or enable an existing one before deleting this.",
    replaceConfirm: "Rebind and delete",
    replaceCancel: "Do not delete",
    emailHint:
      "The email matches the committer of pending commits; case and surrounding whitespace are normalized.",
    boundaryTitle: "Security boundary",
    boundaryBody:
      "These identities are only commit metadata (committer name and email) used for policy matching. GitGuard does not treat user.name / user.email as a remote authentication identity, and it never stores tokens, private keys or URLs containing passwords.",
    deleteHint:
      "Deleting an identity also unbinds every repository that references it and removes it from the global deny list; while it is referenced you must rebind first.",
  },
  repositories: {
    title: "Repositories",
    subtitle:
      "Register local repositories and install the pre-push hook: target refs and commits are shown first, and the original git push only continues after you confirm.",
    listTitle: "Protected repositories",
    empty: "No repositories registered yet.",
    addTitle: "Add a repository",
    addLabel: "Repository path",
    addPlaceholder: "/absolute/path/to/repository",
    addButton: "Add repository",
    adding: "Adding…",
    browseButton: "Choose folder…",
    browsing: "Opening…",
    addWithProtection: "Enable push protection after adding",
    toggleLabel: "Push protection for {path}",
    removeButton: "Remove",
    removeConfirmTitle: "Remove the repository {path}?",
    removeConfirmHint:
      "This uninstalls the GitGuard pre-push hook and deletes the registration entry. If another hook existed before installation it is restored; if the hook has been replaced by another tool, uninstalling is refused and the entry is kept.",
    removeConfirm: "Remove repository",
    removeCancel: "Cancel",
    note: "An existing pre-push hook is first backed up as pre-push.gitguard-backup before the chained script is written. Adding an already registered repository only refreshes its hook script; the protection switch stays as configured in the list.",
  },
  policies: {
    title: "Policies",
    subtitle:
      "Only rules and switches are registered here. Allow decisions are always made in the Rust policy layer by a fixed precedence; UI state is not a security control.",
    globalTitle: "Global default",
    globalHint:
      "Affects only repositories not registered under Repositories; each registered repository follows its own switch.",
    unregisteredProtection:
      "Also confirm pushes from unregistered repositories",
    emergencyTitle: "Emergency switch",
    emergencyLabel: "Temporarily disable all pushes",
    emergencyHint:
      "When on, every push is rejected regardless of repository, identity or branch rules; it affects pushes only, not local commits.",
    orderTitle: "Precedence (highest first)",
    orderStep1: "Emergency disabled: once on, every push is rejected.",
    orderStep2:
      "Explicit deny: a denied identity or a matching deny branch rule rejects directly.",
    orderStep3:
      "High risk: history rewrite or a remote that differs from the snapshot forces confirmation.",
    orderStep4:
      "Repository / identity / branch rules: handled by the first matching explicit rule.",
    orderStep5:
      "Nothing matched: a registered repository uses its own switch, an unregistered one uses the global default.",
    orderStep6:
      "Unreadable or undecidable configuration: the push is rejected (fail-closed).",
    denyTitle: "Denied identities",
    denyLabel: "Deny pushes for this identity",
    denyHint:
      "Turn a switch on here to deny pushes for that identity; you can also toggle it under Identities.",
    denyEmpty: "No identities registered yet.",
    goToIdentities: "Go to identities",
    repoRulesTitle: "Per-repository rules",
    repoRulesHint:
      "Bind an identity, edit branch rules and refresh the remote snapshot for each registered repository.",
    repoRulesEmpty:
      "No repositories registered yet, so there is nothing to configure.",
    boundIdentity: "Bound identity",
    noBoundIdentity: "Unbound",
    bindingModeLabel: "Binding mode",
    bindTargetLabel: "Bound identity",
    identityStatusBrokenHint:
      "The bound identity was removed or disabled, so this repository has no working identity until it is rebound or re-enabled.",
    inspectTitle: "Effective configuration check",
    inspectButton: "Check effective config",
    inspecting: "Checking…",
    expectedLabel: "Expected (configuration)",
    actualLabel: "Effective (git config)",
    noLayers: "No user.name / user.email was read from any layer.",
    envOverrideHint:
      "Git identity environment variables were detected; the actual commit identity may be overridden by them, not just by the layers below.",
    mismatchHint:
      "The effective git config differs from the bound identity; this round only diagnoses, it never writes git config for you.",
    readFailureHint:
      "The repository's git config could not be read, so the result is undeterminable; that does not mean the configuration is fine.",
    inspectBoundaryHint:
      "The check is read-only: it writes no git config, performs no network probe (no ssh -T / git ls-remote), and never takes part in an allow decision.",
    applyTitle: "Apply configuration",
    applyHint:
      "Writes the bound identity into this repository's local Git config (user.name / user.email only); shows the old and new values first, reads them back, and rolls back on a mismatch.",
    applyButton: "Apply configuration…",
    previewing: "Reading the diff…",
    applyTarget: "Target layer: repository local config (local)",
    applyExpected: "Will write",
    applyBefore: "Current local value",
    applyCurrent: "Effective in Git",
    applyNotConfigured: "Not configured",
    applyEnvWarning:
      "Git identity environment variables are set: actual commits may be overridden, and applying the configuration cannot change them.",
    applyConfirm: "Write these values",
    applyCancel: "Cancel",
    applyDone: "Matches the configured identity.",
    noExpectedIdentity:
      "There is no effective identity (unbound, or inherit mode without a global default).",
    pushUrlLabel: "Push URL",
    fetchUrlLabel: "Fetch URL",
    fetchUrlSameAsPush:
      "fetch and push URLs are the same (or an older record did not split them)",
    branchRulesTitle: "Branch rules",
    branchPatternPlaceholder: "feature/*, main, release/**…",
    branchDecisionLabel: "Decision when matched",
    decisionAllow: "Allow",
    decisionDeny: "Deny",
    decisionConfirm: "Confirm",
    addRule: "Add rule",
    removeRule: "Remove",
    saveRules: "Save branch rules",
    noRules: "No branch rules yet.",
    remoteSnapshotTitle: "Remote snapshot",
    syncRemotes: "Refresh remotes",
    syncingRemotes: "Refreshing…",
    noRemotes:
      "No remote snapshot yet; use Refresh remotes to read from the repository.",
    remoteUrlChanged:
      "When a remote URL differs from the snapshot, pushes are forced to confirm.",
    channelTitle: "Confirmation channel",
    channelBody:
      "Pushes in a terminal are confirmed by the CLI in that terminal; without a controlling terminal (graphical clients) the desktop app asks instead. The channel is chosen from the environment and cannot be configured.",
    timeoutHint: "The confirmation timeout is changed under Settings.",
    openSettings: "Open settings",
    goToRepositories: "Go to repositories",
  },
  approval: {
    title: "Approvals",
    subtitle:
      "Before confirming, review the repository, remote, target refs and commits.",
    pendingTitle: "A push request is waiting",
    pendingBody:
      "Only one request is kept at a time; when a new one arrives, the previous request is cancelled.",
    goToApproval: "Go to the request",
    emptyTitle: "No push is waiting for confirmation",
    emptyBody:
      "When a graphical client (SourceTree, Fork, VS Code, …) triggers a push, the request appears here. You must type yes before the countdown ends.",
    flowTitle: "How confirmation works",
    flowStep1:
      "The hook intercepts git push and reads the target refs and commits.",
    flowStep2:
      "The desktop app shows the request and waits for yes before the countdown ends.",
    flowStep3:
      "After you confirm, refs are verified again; only then is the push allowed, and the original git push still performs it.",
    flowTerminal:
      "Pushes started in a terminal are confirmed there and never appear here.",
    readOnly:
      "Without a desktop backend, confirmation requests cannot be received.",
  },
  audit: {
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
  },
  settings: {
    title: "Settings",
    subtitle:
      "Application-level preferences: interface language, confirmation timeout and shortcuts.",
    backHint: "Press Esc or choose Back to return to the previous page.",
    languageTitle: "Interface language",
    languageHint:
      "Takes effect immediately and is remembered; the native menu follows.",
    behaviorTitle: "Confirmation behavior",
    timeoutLabel: "Confirmation timeout (seconds)",
    timeoutHint:
      "1–3600 seconds; both terminal and desktop confirmation use this limit.",
    timeoutSave: "Save",
    timeoutSaved: "Saved",
    shortcutsTitle: "Keyboard shortcuts",
    shortcutSettings: "Open settings",
    shortcutClose: "Close settings",
    shortcutConfirm:
      "Confirming a push always requires typing yes; there is no shortcut",
    configTitle: "Configuration file",
    configPathLabel: "Path",
    configPathHint:
      "Read-only. Change settings through the UI; GitGuard never overwrites a configuration file it cannot read.",
    aboutTitle: "About",
    aboutBody:
      "GitGuard is a local-first Git push protection tool. This is the push confirmation MVP and supports macOS / Linux only.",
  },
  language: {
    label: "Interface language",
  },
  push: {
    title: "Confirm push",
    intro:
      "The following changes are about to be pushed. Review them carefully.",
    repository: "Repository",
    remote: "Remote",
    remoteUrl: "Remote URL",
    targetRef: "Target ref",
    sourceRef: "Local ref",
    commits: "Commits to push",
    noCommits: "No new commits",
    kind: {
      create: "This creates a new remote branch",
      update: "This updates a remote branch",
      rewrite:
        "Non-fast-forward update: if the remote accepts this push, commits on the remote that are missing locally will be dropped (usually --force / --force-with-lease)",
      delete: "This deletes a remote branch",
    },
    yesLabel: 'Type "yes" to perform this push',
    inputPlaceholder: "yes",
    confirmButton: "Confirm this push",
    cancelButton: "Cancel",
    executing: "Confirming…",
    remaining: "Time left to confirm: {seconds}s",
    expired: "Confirmation timed out; the push was rejected.",
    confirmed:
      "Confirmed. The original git push will continue; check the push result in your terminal or Git client.",
  },
  commit: {
    sha: "SHA",
    author: "Author",
    time: "Time",
    expand: "Show all {count}",
    collapse: "Collapse",
    empty: "No commits to display.",
  },
  errors: {
    unknown:
      "The operation failed for an unrecognized reason; pushes remain rejected.",
    configuration_unreadable:
      "The configuration file cannot be read, so writing has stopped to avoid overwriting it.",
    configuration_write_failed: "The configuration file could not be written.",
    repository_not_found: "No configuration entry for that repository.",
    hook_install_failed: "Installing the hook failed.",
    hook_uninstall_failed:
      "Uninstalling the hook failed, so the repository is still registered and its hook file was left untouched.",
    cli_binary_not_found:
      "The gitguard CLI could not be found, so the hook was not written.",
    not_a_repository: "The selected path is not a Git repository.",
    path_not_absolute:
      "Enter an absolute repository path (the Choose folder button fills one in); a relative path cannot be resolved.",
    no_pending_request: "That confirmation request timed out or was cancelled.",
    request_invalid:
      "The repository changed while confirming; the push was dropped.",
    invalid_timeout:
      "The timeout must be a whole number of seconds from 1 to 3600.",
    ipc_unavailable:
      "The desktop IPC service is not running, so hooks cannot connect.",
    internal_error: "Internal desktop error.",
    audit_unreadable: "The audit file cannot be read.",
    diagnostics_write_failed:
      "The diagnostics summary could not be written to the configuration directory.",
    identity_invalid:
      "The identity name or email is invalid, so it was not saved.",
    identity_not_found:
      "That identity could not be found; it may have been deleted.",
    identity_in_use:
      "That identity is still bound by repositories or is the global default, so it was not removed.",
    identity_apply_unavailable:
      "There is no identity to apply (unbound, broken binding, or the Git config cannot be read).",
    identity_apply_failed:
      "Writing the repository's local Git config failed; a rollback was attempted.",
    identity_apply_verification_failed:
      "The read-back did not match, so the change was rolled back; check worktree config or hand-edited Git config.",
    branch_rule_invalid:
      "The branch rule is invalid (empty pattern, forbidden characters, or an unknown decision).",
    remote_sync_failed:
      "The repository remotes could not be read, so the snapshot was not refreshed.",
    hints: {
      unknown:
        "Copy the diagnostics summary and retry; if it persists, check the IPC and hook status.",
      configuration_unreadable:
        "Check that the configuration file is valid JSON; GitGuard never overwrites a file it cannot read.",
      configuration_write_failed:
        "Make sure the configuration directory is writable (permissions and disk space), then retry.",
      repository_not_found:
        "Refresh the settings page; the repository may have been removed from the list.",
      hook_install_failed:
        "Make sure .git/hooks is writable, then add the repository again from Repositories.",
      hook_uninstall_failed:
        "Check whether .git/hooks/pre-push was replaced by another tool or edited by hand; fix that file, then try removing again.",
      cli_binary_not_found:
        "Keep the gitguard CLI next to the desktop app, or set GITGUARD_CLI_PATH.",
      not_a_repository:
        "Choose a directory that contains .git; subdirectories must also be inside a Git repository.",
      path_not_absolute: "Use Choose folder to fill in an absolute path.",
      no_pending_request:
        "The request may have timed out or been cancelled; start the push again from your terminal or Git client.",
      request_invalid:
        "The repository changed while confirming; review what will be pushed and try again.",
      invalid_timeout: "Enter a whole number of seconds from 1 to 3600.",
      ipc_unavailable:
        "Restart the desktop app; if it persists, check whether the socket file in the configuration directory is in use.",
      internal_error:
        "Restart the desktop app and retry; if it still fails, copy the diagnostics summary.",
      audit_unreadable:
        "Check the audit file path and permissions; a deleted file is recreated by the next push.",
      diagnostics_write_failed:
        "Make sure the configuration directory is writable, or copy the summary instead.",
      identity_invalid:
        "Check that the name is non-empty and free of control characters, and the email has a complete user and domain part.",
      identity_not_found:
        "Refresh the identities list; the identity may have been deleted in another view.",
      identity_in_use:
        "Pick an identity that takes over the bindings in the delete dialog, or switch those repositories to inherit mode / unbind them under Policies first.",
      identity_apply_unavailable:
        "Bind an active identity (or set a global default) under Policies first, then retry.",
      identity_apply_failed:
        "Make sure the repository's .git/config is writable, then retry; a failure leaves no partial change.",
      identity_apply_verification_failed:
        "Check whether the repository uses worktree config that overrides user.name / user.email, then retry.",
      branch_rule_invalid:
        "The pattern must be non-empty, within the length limit, and free of whitespace, control characters, braces and backslashes; the decision must be allow, deny, or confirm.",
      remote_sync_failed:
        "Confirm the path is still a valid repository with a configured remote, then add it again from Repositories.",
    },
  },
} satisfies MessageSchema;

export default enUS;
