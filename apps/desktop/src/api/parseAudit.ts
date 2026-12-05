import { isRecord, readOptionalString } from "./guards";
import {
  isAuditChannelCode,
  isAuditEventCode,
  isAuditResultCode,
  isConfigAuditActionCode,
  isIdentityAuditActionCode,
} from "../statusCodes";
import type {
  AuditEvent,
  AuditLog,
  ConfigAuditEvent,
  IdentityAuditEvent,
} from "./shapes";

function parseAuditEvent(value: unknown): AuditEvent | null {
  if (!isRecord(value)) {
    return null;
  }
  const {
    timestampEpochSecs,
    timestamp,
    reasonCode,
    repositoryPath,
    remoteName,
    remoteUrl,
    refCount,
  } = value;

  if (
    typeof timestampEpochSecs !== "number" ||
    typeof timestamp !== "string" ||
    typeof reasonCode !== "string" ||
    typeof repositoryPath !== "string" ||
    typeof remoteName !== "string" ||
    typeof remoteUrl !== "string" ||
    typeof refCount !== "number" ||
    !isAuditEventCode(value.event) ||
    !isAuditResultCode(value.result) ||
    !isAuditChannelCode(value.channel)
  ) {
    return null;
  }

  const repositoryId = readOptionalString(value, "repositoryId");
  const requestId = readOptionalString(value, "requestId");
  // 键存在但不是字符串属于形状不对：不能把它当成「没有 id」继续渲染。
  if (!repositoryId.valid || !requestId.valid) {
    return null;
  }

  return {
    timestampEpochSecs,
    timestamp,
    event: value.event,
    result: value.result,
    reasonCode,
    channel: value.channel,
    repositoryPath,
    repositoryId: repositoryId.value,
    remoteName,
    remoteUrl,
    requestId: requestId.value,
    refCount,
  };
}

/** 把 command 返回值收窄为审计页数据；形状不完整时返回 null（不展示猜测内容）。 */
export function parseAuditLog(value: unknown): AuditLog | null {
  if (
    !isRecord(value) ||
    !Array.isArray(value.events) ||
    !Array.isArray(value.identityEvents)
  ) {
    return null;
  }
  const { path, retentionDays, maxEntries, skippedLines, truncated } = value;
  if (
    typeof path !== "string" ||
    typeof retentionDays !== "number" ||
    typeof maxEntries !== "number" ||
    typeof skippedLines !== "number" ||
    typeof truncated !== "boolean"
  ) {
    return null;
  }

  const events: AuditEvent[] = [];
  for (const entry of value.events) {
    const event = parseAuditEvent(entry);
    if (event === null) {
      return null;
    }
    events.push(event);
  }

  const identityEvents: IdentityAuditEvent[] = [];
  for (const entry of value.identityEvents) {
    const event = parseIdentityAuditEvent(entry);
    if (event === null) {
      return null;
    }
    identityEvents.push(event);
  }

  // 旧版后端没有 `configEvents`：缺省按空列表处理；显式传 null 或其它类型
  // 仍属于形状不对，整页拒绝，不能把它当成「没有配置变更」。
  const configEvents: ConfigAuditEvent[] = [];
  const rawConfigEvents =
    value.configEvents === undefined ? [] : value.configEvents;
  if (!Array.isArray(rawConfigEvents)) {
    return null;
  }
  for (const entry of rawConfigEvents) {
    const event = parseConfigAuditEvent(entry);
    if (event === null) {
      return null;
    }
    configEvents.push(event);
  }

  const loadError = readOptionalString(value, "loadError");
  const configError = readOptionalString(value, "configError");
  const ipcError = readOptionalString(value, "ipcError");
  if (!loadError.valid || !configError.valid || !ipcError.valid) {
    return null;
  }

  return {
    path,
    retentionDays,
    maxEntries,
    events,
    identityEvents,
    configEvents,
    skippedLines,
    truncated,
    loadError: loadError.value,
    configError: configError.value,
    ipcError: ipcError.value,
  };
}

function parseConfigAuditEvent(value: unknown): ConfigAuditEvent | null {
  if (!isRecord(value)) {
    return null;
  }
  const { timestampEpochSecs, timestamp, action, resultCode } = value;
  if (
    typeof timestampEpochSecs !== "number" ||
    typeof timestamp !== "string" ||
    !isConfigAuditActionCode(action) ||
    typeof resultCode !== "string"
  ) {
    return null;
  }
  const targetLabel = readOptionalString(value, "targetLabel");
  const targetId = readOptionalString(value, "targetId");
  const repositoryId = readOptionalString(value, "repositoryId");
  if (!targetLabel.valid || !targetId.valid || !repositoryId.valid) {
    return null;
  }
  return {
    timestampEpochSecs,
    timestamp,
    action,
    resultCode,
    targetLabel: targetLabel.value,
    targetId: targetId.value,
    repositoryId: repositoryId.value,
  };
}

function parseIdentityAuditEvent(value: unknown): IdentityAuditEvent | null {
  if (!isRecord(value)) {
    return null;
  }
  const { timestampEpochSecs, timestamp, action, resultCode } = value;
  if (
    typeof timestampEpochSecs !== "number" ||
    typeof timestamp !== "string" ||
    !isIdentityAuditActionCode(action) ||
    typeof resultCode !== "string"
  ) {
    return null;
  }
  const targetLabel = readOptionalString(value, "targetLabel");
  const targetId = readOptionalString(value, "targetId");
  const repositoryId = readOptionalString(value, "repositoryId");
  if (!targetLabel.valid || !targetId.valid || !repositoryId.valid) {
    return null;
  }
  return {
    timestampEpochSecs,
    timestamp,
    action,
    resultCode,
    targetLabel: targetLabel.value,
    targetId: targetId.value,
    repositoryId: repositoryId.value,
  };
}
