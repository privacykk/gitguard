import type { MessageSchema } from "../zh-CN";

const approval = {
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
} satisfies MessageSchema["approval"];

export default approval;
