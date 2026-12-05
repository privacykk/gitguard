import { isRecord } from "./guards";
import type {
  CommitInfo,
  PushConfirmation,
  RefKind,
  RefPreview,
} from "./shapes";

const REF_KINDS: readonly RefKind[] = ["create", "update", "rewrite", "delete"];

function parseRefKind(value: unknown): RefKind | null {
  return REF_KINDS.find((kind) => kind === value) ?? null;
}

function parseCommitInfo(value: unknown): CommitInfo | null {
  if (!isRecord(value)) {
    return null;
  }
  const { sha, shortSha, author, timestamp, subject } = value;
  if (
    typeof sha !== "string" ||
    typeof shortSha !== "string" ||
    typeof author !== "string" ||
    typeof timestamp !== "string" ||
    typeof subject !== "string"
  ) {
    return null;
  }
  return { sha, shortSha, author, timestamp, subject };
}

function parseRefPreview(value: unknown): RefPreview | null {
  if (!isRecord(value)) {
    return null;
  }
  const kind = parseRefKind(value.kind);
  if (
    kind === null ||
    typeof value.localRef !== "string" ||
    typeof value.remoteRef !== "string" ||
    !Array.isArray(value.commits)
  ) {
    return null;
  }

  const commits: CommitInfo[] = [];
  for (const entry of value.commits) {
    const commit = parseCommitInfo(entry);
    if (commit === null) {
      return null;
    }
    commits.push(commit);
  }

  return {
    localRef: value.localRef,
    remoteRef: value.remoteRef,
    kind,
    commits,
  };
}

/** 把 command 返回值收窄为待确认请求；形状不完整时返回 null。 */
export function parsePushConfirmation(value: unknown): PushConfirmation | null {
  if (!isRecord(value)) {
    return null;
  }
  const {
    requestId,
    repositoryPath,
    remoteName,
    remoteUrl,
    refs,
    timeoutSeconds,
    receivedAtEpochSecs,
  } = value;

  if (
    typeof requestId !== "string" ||
    typeof repositoryPath !== "string" ||
    typeof remoteName !== "string" ||
    typeof remoteUrl !== "string" ||
    typeof timeoutSeconds !== "number" ||
    typeof receivedAtEpochSecs !== "number" ||
    !Array.isArray(refs)
  ) {
    return null;
  }

  const parsedRefs: RefPreview[] = [];
  for (const entry of refs) {
    const ref = parseRefPreview(entry);
    if (ref === null) {
      return null;
    }
    parsedRefs.push(ref);
  }

  return {
    requestId,
    repositoryPath,
    remoteName,
    remoteUrl,
    refs: parsedRefs,
    timeoutSeconds,
    receivedAtEpochSecs,
  };
}
