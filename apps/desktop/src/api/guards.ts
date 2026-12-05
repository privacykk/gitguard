/** 形状校验共用的基础读取函数；只服务本目录的 `parse*`，不对外导出。 */

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

export function parseStringArray(value: unknown): string[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  return value.every((entry) => typeof entry === "string")
    ? (value as string[])
    : null;
}

/**
 * 读取可选字符串字段的结果。
 *
 * `valid` 为 false 表示「键存在但不是字符串」：调用方必须拒绝整条记录，
 * 而不是把类型错误的字段静默改写成 null（与整体形状校验的严格度一致）。
 */
export interface OptionalStringField {
  valid: boolean;
  value: string | null;
}

export function readOptionalString(
  record: Record<string, unknown>,
  key: string,
): OptionalStringField {
  if (!(key in record)) {
    return { valid: true, value: null };
  }
  const value = record[key];
  if (value === null) {
    return { valid: true, value: null };
  }
  return typeof value === "string"
    ? { valid: true, value }
    : { valid: false, value: null };
}
