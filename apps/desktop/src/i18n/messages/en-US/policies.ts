import type { MessageSchema } from "../zh-CN";

const policies = {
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
} satisfies MessageSchema["policies"];

export default policies;
