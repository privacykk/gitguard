import {
  isIdentityConfigStatusCode,
  isIdentityStatusCode,
} from "../statusCodes";
import { isRecord } from "./guards";
import type {
  Identity,
  IdentityApplyPreview,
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

/**
 * 把 `preview_identity_apply` / `apply_identity_config` 的返回值收窄为预览形状。
 *
 * 形状不对时返回 null：界面宁可不显示，也不能拿一份猜出来的差异让用户确认写入。
 */
export function parseIdentityApplyPreview(
  value: unknown,
): IdentityApplyPreview | null {
  if (!isRecord(value)) {
    return null;
  }
  const nullableString = (field: unknown): field is string | null =>
    field === null || typeof field === "string";
  if (
    typeof value.repositoryId !== "string" ||
    typeof value.repositoryPath !== "string" ||
    typeof value.expectedName !== "string" ||
    typeof value.expectedEmail !== "string" ||
    !nullableString(value.currentName) ||
    !nullableString(value.currentEmail) ||
    !nullableString(value.localName) ||
    !nullableString(value.localEmail) ||
    typeof value.envOverride !== "boolean" ||
    !isIdentityConfigStatusCode(value.status)
  ) {
    return null;
  }
  return {
    repositoryId: value.repositoryId,
    repositoryPath: value.repositoryPath,
    expectedName: value.expectedName,
    expectedEmail: value.expectedEmail,
    currentName: value.currentName,
    currentEmail: value.currentEmail,
    localName: value.localName,
    localEmail: value.localEmail,
    envOverride: value.envOverride,
    status: value.status,
  };
}
