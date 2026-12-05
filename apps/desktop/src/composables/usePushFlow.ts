import { onUnmounted, ref, type Ref } from "vue";

import {
  cancelPush,
  confirmPush,
  getPendingPush,
  listenPushRequests,
  type PushConfirmation,
} from "../api";
import type { AppView } from "../navigation";

/** 确认成功提示的停留时长（毫秒），避免提示看起来像常驻状态。 */
const CONFIRMED_NOTICE_MS = 8000;

interface PushFlowDeps {
  /** 浏览器里直接打开 Vite 时没有后端，不轮询也不监听事件。 */
  desktopAvailable: boolean;
  busy: Ref<boolean>;
  navigate: (view: AppView) => void;
  clearError: () => void;
  setError: (reason: unknown) => void;
  loadSettings: () => Promise<void>;
}

/**
 * 待确认请求：轮询、确认 / 取消与成功提示。
 *
 * 这里不判断能不能推送——确认文本原样交给 Rust 再校验一次；界面状态只影响展示。
 */
export function usePushFlow(deps: PushFlowDeps) {
  /** 当前的待确认请求；非空时界面提供确认入口。 */
  const pending = ref<PushConfirmation | null>(null);
  /** 上一次确认是否已回给 CLI；为 true 时显示「原 git push 将继续」的提示。 */
  const confirmed = ref(false);

  let pollTimer: number | undefined;
  let noticeTimer: number | undefined;
  let stopListening: (() => void) | undefined;

  /**
   * 应用一次待确认请求。
   *
   * 新请求有时效性：无论用户停在哪一页都切到确认页；已处理的请求不改变当前页面。
   */
  function applyPending(next: PushConfirmation | null): void {
    if (next !== null && next.requestId !== pending.value?.requestId) {
      confirmed.value = false;
      deps.clearError();
      deps.navigate("approval");
    }
    pending.value = next;
  }

  /** 轮询待确认请求：既用于初次加载，也用于发现超时后的自动关闭。 */
  async function refreshPending(): Promise<void> {
    try {
      applyPending(await getPendingPush());
    } catch {
      // 读取失败时不改变界面状态：真正的拒绝由 Hook 侧的 fail-closed 保证。
    }
  }

  /** 显示确认成功提示，并在一段时间后自动收起。 */
  function showConfirmed(): void {
    confirmed.value = true;
    if (noticeTimer !== undefined) {
      window.clearTimeout(noticeTimer);
    }
    noticeTimer = window.setTimeout(() => {
      confirmed.value = false;
      noticeTimer = undefined;
    }, CONFIRMED_NOTICE_MS);
  }

  /**
   * 确认推送。
   *
   * `confirmationText` 是确认框里手输的原始文本，原样透传给 Rust 再校验一次。
   * 只有命令成功才清掉 `pending`：失败时后端请求可能仍在等待确认，
   * 若这里先清空，紧随的轮询会把它「复活」并顺手抹掉刚设置的错误提示（BUG-12）。
   */
  async function handleConfirm(confirmationText: string): Promise<void> {
    const current = pending.value;
    if (current === null) {
      return;
    }

    deps.busy.value = true;
    deps.clearError();
    try {
      await confirmPush(current.requestId, confirmationText);
      showConfirmed();
      pending.value = null;
    } catch (reason) {
      deps.setError(reason);
    } finally {
      deps.busy.value = false;
      await deps.loadSettings().catch(() => undefined);
    }
  }

  /**
   * 取消推送。
   *
   * 与确认一致：只有命令成功才清 `pending`。取消失败是典型场景——后端请求
   * 仍然 pending，清空后轮询会立刻复活同一个请求并清掉失败原因（BUG-12）。
   */
  async function handleCancel(): Promise<void> {
    const current = pending.value;
    if (current === null) {
      return;
    }

    deps.busy.value = true;
    try {
      await cancelPush(current.requestId);
      pending.value = null;
    } catch (reason) {
      deps.setError(reason);
    } finally {
      deps.busy.value = false;
      await refreshPending();
    }
  }

  /** 初次加载完成后开始轮询；浏览器里的只读页面不轮询。 */
  function startPolling(): void {
    if (!deps.desktopAvailable) {
      return;
    }
    pollTimer = window.setInterval(() => {
      void refreshPending();
    }, 1000);
  }

  /** 监听桌面端推送事件；事件通道不可用时仍靠轮询，功能不受影响。 */
  async function listenForPushRequests(): Promise<void> {
    if (!deps.desktopAvailable) {
      return;
    }
    try {
      stopListening = await listenPushRequests(applyPending);
    } catch {
      // 事件通道不可用时仍靠轮询，功能不受影响。
    }
  }

  onUnmounted(() => {
    if (pollTimer !== undefined) {
      window.clearInterval(pollTimer);
    }
    if (noticeTimer !== undefined) {
      window.clearTimeout(noticeTimer);
    }
    stopListening?.();
  });

  return {
    pending,
    confirmed,
    applyPending,
    refreshPending,
    showConfirmed,
    handleConfirm,
    handleCancel,
    startPolling,
    listenForPushRequests,
  };
}