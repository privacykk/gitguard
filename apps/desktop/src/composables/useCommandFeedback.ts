import { ref } from "vue";

import {
  commandErrorCode,
  toCommandErrorHintKey,
  toCommandErrorMessageKey,
} from "../statusCodes";

/**
 * 稳定错误码与对应文案键。
 *
 * 命令失败时由调用方把原始错误交给 `setError`；这里只做「稳定码 → 文案键」的
 * 收窄，不解析错误文本，也不改变任何命令结果。
 */
export function useCommandFeedback() {
  const errorCode = ref<string | null>(null);
  const errorKey = ref<string | null>(null);
  const errorHintKey = ref<string | null>(null);

  function setError(reason: unknown): void {
    const code = commandErrorCode(reason);
    errorCode.value = code;
    errorKey.value = toCommandErrorMessageKey(code);
    errorHintKey.value = toCommandErrorHintKey(code);
  }

  /** 清掉上一次的错误提示；新操作开始时调用，避免旧建议误导。 */
  function clearError(): void {
    errorCode.value = null;
    errorKey.value = null;
    errorHintKey.value = null;
  }

  return { errorCode, errorKey, errorHintKey, setError, clearError };
}