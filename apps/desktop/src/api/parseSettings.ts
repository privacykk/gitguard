import { isRecord, parseStringArray, readOptionalString } from "./guards";
import { parseIdentity } from "./parseIdentity";
import {
  isBindingModeCode,
  isRepoIdentityStatusCode,
} from "../statusCodes";
import type {
  BranchDecisionCode,
  BranchRule,
  Identity,
  RemoteSnapshot,
  RepositorySettings,
  Settings,
} from "./shapes";

const BRANCH_DECISIONS: readonly BranchDecisionCode[] = [
  "allow",
  "deny",
  "confirm",
];

function parseBranchRule(value: unknown): BranchRule | null {
  if (!isRecord(value) || typeof value.pattern !== "string") {
    return null;
  }
  const decision = BRANCH_DECISIONS.find((code) => code === value.decision);
  return decision === undefined ? null : { pattern: value.pattern, decision };
}

function parseRemoteSnapshot(value: unknown): RemoteSnapshot | null {
  if (!isRecord(value)) {
    return null;
  }
  const { name, url, fetchUrl } = value;
  if (typeof name !== "string" || typeof url !== "string") {
    return null;
  }
  if (!(fetchUrl === null || typeof fetchUrl === "string")) {
    return null;
  }
  return { name, url, fetchUrl: fetchUrl ?? null };
}

export function parseSettings(value: unknown): Settings | null {
  if (!isRecord(value) || !isRecord(value.global)) {
    return null;
  }

  const {
    requireConfirmationForUnregisteredRepositories,
    confirmationTimeoutSeconds,
    emergencyPushDisabled,
    deniedIdentityIds,
    defaultIdentityId,
  } = value.global;
  if (
    typeof requireConfirmationForUnregisteredRepositories !== "boolean" ||
    typeof confirmationTimeoutSeconds !== "number" ||
    typeof emergencyPushDisabled !== "boolean" ||
    !(defaultIdentityId === null || typeof defaultIdentityId === "string") ||
    !Array.isArray(value.repositories) ||
    !Array.isArray(value.identities)
  ) {
    return null;
  }
  const parsedDenied = parseStringArray(deniedIdentityIds);
  if (parsedDenied === null) {
    return null;
  }

  const repositories: RepositorySettings[] = [];
  for (const entry of value.repositories) {
    if (!isRecord(entry)) {
      return null;
    }
    const {
      repositoryId,
      canonicalPath,
      pushConfirmationEnabled,
      hookStatus,
      boundIdentityId,
      bindingMode,
      identityStatus,
      branchRules,
      remotes,
    } = entry;
    if (
      typeof repositoryId !== "string" ||
      typeof canonicalPath !== "string" ||
      typeof pushConfirmationEnabled !== "boolean" ||
      typeof hookStatus !== "string" ||
      !(boundIdentityId === null || typeof boundIdentityId === "string") ||
      !isBindingModeCode(bindingMode) ||
      !isRepoIdentityStatusCode(identityStatus) ||
      !Array.isArray(branchRules) ||
      !Array.isArray(remotes)
    ) {
      return null;
    }
    const parsedRules: BranchRule[] = [];
    for (const rule of branchRules) {
      const parsed = parseBranchRule(rule);
      if (parsed === null) {
        return null;
      }
      parsedRules.push(parsed);
    }
    const parsedRemotes: RemoteSnapshot[] = [];
    for (const remote of remotes) {
      const parsed = parseRemoteSnapshot(remote);
      if (parsed === null) {
        return null;
      }
      parsedRemotes.push(parsed);
    }
    repositories.push({
      repositoryId,
      canonicalPath,
      pushConfirmationEnabled,
      hookStatus,
      boundIdentityId,
      bindingMode,
      identityStatus,
      branchRules: parsedRules,
      remotes: parsedRemotes,
    });
  }

  const identities: Identity[] = [];
  for (const entry of value.identities) {
    const identity = parseIdentity(entry);
    if (identity === null) {
      return null;
    }
    identities.push(identity);
  }

  if (typeof value.configPath !== "string") {
    return null;
  }
  const configError = readOptionalString(value, "configError");
  const ipcError = readOptionalString(value, "ipcError");
  if (!configError.valid || !ipcError.valid) {
    return null;
  }

  return {
    global: {
      requireConfirmationForUnregisteredRepositories,
      confirmationTimeoutSeconds,
      emergencyPushDisabled,
      deniedIdentityIds: parsedDenied,
      defaultIdentityId: defaultIdentityId ?? null,
    },
    repositories,
    identities,
    configError: configError.value,
    ipcError: ipcError.value,
    configPath: value.configPath,
  };
}
