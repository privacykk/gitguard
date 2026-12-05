import type { MessageSchema } from "../zh-CN";

const repositories = {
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
} satisfies MessageSchema["repositories"];

export default repositories;
