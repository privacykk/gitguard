import type { MessageSchema } from "../zh-CN";

const push = {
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
} satisfies MessageSchema["push"];

export default push;
