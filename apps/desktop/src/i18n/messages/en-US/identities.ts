import type { MessageSchema } from "../zh-CN";

const identities = {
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
} satisfies MessageSchema["identities"];

export default identities;
