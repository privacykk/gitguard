import {
  isIdentityConfigStatusCode,
  isIdentityStatusCode,
} from "../statusCodes";
import { isRecord } from "./guards";
import type {
  Identity,
  IdentityConfig,
  IdentityConfigLayer,
  IdentityFields,
} from "./shapes";

export function parseIdentity(value: unknown): Identity | null {
  if (!isRecord(value)) {
    return null;
  }
  const { identityId, label, name, email, denied, status, isDefault } = value;
  if (
    typeof identityId !== "string" ||
    typeof label !== "string" ||
    typeof name !== "string" ||
    typeof email !== "string" ||
    typeof denied !== "boolean" ||
    !isIdentityStatusCode(status) ||
    typeof isDefault !== "boolean" ||
    typeof value.referencedRepoCount !== "number"
  ) {
    return null;
  }
  return {
    identityId,
    label,
    name,
    email,
    denied,
    status,
    isDefault,
    referencedRepoCount: value.referencedRepoCount,
  };
}

function parseIdentityFields(value: unknown): IdentityFields | null {
  if (!isRecord(value)) {
    return null;
  }
  const { name, email } = value;
  const read = (entry: unknown): string | null | undefined => {
    if (entry === null || entry === undefined) {
      return null;
    }
    return typeof entry === "string" ? entry : undefined;
  };
  const parsedName = read(name);
  const parsedEmail = read(email);
  // 任何一个字段是「非字符串且非空」都是形状不对，不帮它转成字符串。
  return parsedName === undefined || parsedEmail === undefined
    ? null
    : { name: parsedName, email: parsedEmail };
}

/**
 * 把 `inspect_identity_config` 的返回值收窄为诊断结果；形状不对时返回 null。
 *
 * 诊断只用于展示：拿不到形状正确的结果时宁可不显示，也不能把它当成「配置正常」。
 */
export function parseIdentityConfig(value: unknown): IdentityConfig | null {
  if (!isRecord(value) || !Array.isArray(value.layers)) {
    return null;
  }
  if (!isIdentityConfigStatusCode(value.status)) {
    return null;
  }
  if (
    typeof value.envOverride !== "boolean" ||
    typeof value.mismatch !== "boolean"
  ) {
    return null;
  }
  if (!(value.expected === null || isRecord(value.expected))) {
    return null;
  }
  if (!(value.actual === null || isRecord(value.actual))) {
    return null;
  }
  const expected =
    value.expected === null ? null : parseIdentityFields(value.expected);
  const actual =
    value.actual === null ? null : parseIdentityFields(value.actual);
  if (value.expected !== null && expected === null) {
    return null;
  }
  if (value.actual !== null && actual === null) {
    return null;
  }

  const layers: IdentityConfigLayer[] = [];
  for (const entry of value.layers) {
    if (
      !isRecord(entry) ||
      typeof entry.key !== "string" ||
      typeof entry.value !== "string" ||
      typeof entry.scope !== "string"
    ) {
      return null;
    }
    layers.push({ key: entry.key, value: entry.value, scope: entry.scope });
  }

  return {
    status: value.status,
    expected,
    actual,
    layers,
    envOverride: value.envOverride,
    mismatch: value.mismatch,
  };
}
