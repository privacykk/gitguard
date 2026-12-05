import type { MessageSchema } from "../zh-CN";

const errors = {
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
} satisfies MessageSchema["errors"];

export default errors;
