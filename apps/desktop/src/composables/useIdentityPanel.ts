import { ref } from "vue";

import {
  applyIdentityConfig,
  inspectIdentityConfig,
  previewIdentityApply,
  type IdentityApplyPreview,
  type IdentityConfig,
} from "../api";

interface IdentityPanelDeps {
  clearError: () => void;
  setError: (reason: unknown) => void;
  loadSettings: () => Promise<void>;
}

/**
 * 身份配置的只读诊断与「应用配置」。
 *
 * 诊断与应用配置都不参与放行判断；应用配置只在用户确认后写仓库本地配置，
 * 失败时后端已回滚，这里只展示稳定错误码。
 */
export function useIdentityPanel(deps: IdentityPanelDeps) {
  /**
   * 身份配置诊断结果（仓库 id → 结果）。
   *
   * 只存在内存里，切换仓库重新检测才刷新；这些结果只用于展示，
   * 不参与任何放行判断，也不写入配置。
   */
  const identityConfigs = ref<Record<string, IdentityConfig>>({});
  /** 「应用配置」的差异预览（仓库 id → 预览）；确认写入前只读。 */
  const identityApplyPreviews = ref<Record<string, IdentityApplyPreview>>({});
  /** 正在检测的仓库 id；为空表示没有进行中的只读诊断。 */
  const inspectingRepositoryId = ref<string | null>(null);
  /** 正在读取预览 / 正在写入的仓库 id；同一时间只允许一个 Git 写操作。 */
  const previewingRepositoryId = ref<string | null>(null);
  const applyingRepositoryId = ref<string | null>(null);

  /** 配置重载后旧诊断与预览都不再代表当前配置，一律丢弃。 */
  function reset(): void {
    identityConfigs.value = {};
    identityApplyPreviews.value = {};
  }

  /**
   * 只读诊断一个仓库的身份配置。
   *
   * 后端不写 Git 配置、不做网络探测；失败只弹错误提示，不影响任何开关。
   */
  async function inspect(repositoryId: string): Promise<void> {
    if (inspectingRepositoryId.value !== null) {
      return;
    }
    inspectingRepositoryId.value = repositoryId;
    deps.clearError();
    try {
      const config = await inspectIdentityConfig(repositoryId);
      identityConfigs.value = {
        ...identityConfigs.value,
        [repositoryId]: config,
      };
    } catch (reason) {
      deps.setError(reason);
    } finally {
      inspectingRepositoryId.value = null;
    }
  }

  /**
   * 只读预览「应用配置」：显示目标层、改前 / 改后值与环境变量提醒。
   *
   * 预览本身不写任何 Git 配置；失败只弹错误提示。
   */
  async function previewApply(repositoryId: string): Promise<void> {
    if (
      previewingRepositoryId.value !== null ||
      applyingRepositoryId.value !== null
    ) {
      return;
    }
    previewingRepositoryId.value = repositoryId;
    deps.clearError();
    try {
      const preview = await previewIdentityApply(repositoryId);
      identityApplyPreviews.value = {
        ...identityApplyPreviews.value,
        [repositoryId]: preview,
      };
    } catch (reason) {
      deps.setError(reason);
    } finally {
      previewingRepositoryId.value = null;
    }
  }

  /**
   * 用户确认后写入仓库本地 Git 配置。
   *
   * 命令失败时后端已尝试回滚；界面只展示错误，不自行认为写入成功。
   * 成功后重新读取设置与预览，让「配置生效检测」反映真实状态。
   */
  async function apply(repositoryId: string): Promise<void> {
    if (
      applyingRepositoryId.value !== null ||
      previewingRepositoryId.value !== null ||
      identityApplyPreviews.value[repositoryId] === undefined
    ) {
      return;
    }
    applyingRepositoryId.value = repositoryId;
    deps.clearError();
    try {
      const preview = await applyIdentityConfig(repositoryId);
      identityApplyPreviews.value = {
        ...identityApplyPreviews.value,
        [repositoryId]: preview,
      };
      await deps.loadSettings();
      identityApplyPreviews.value = { [repositoryId]: preview };
    } catch (reason) {
      deps.setError(reason);
    } finally {
      applyingRepositoryId.value = null;
    }
  }

  /** 取消预览：只丢弃本地展示，不影响任何配置。 */
  function cancelApply(repositoryId: string): void {
    const next = { ...identityApplyPreviews.value };
    delete next[repositoryId];
    identityApplyPreviews.value = next;
  }

  return {
    identityConfigs,
    identityApplyPreviews,
    inspectingRepositoryId,
    previewingRepositoryId,
    applyingRepositoryId,
    reset,
    inspect,
    previewApply,
    apply,
    cancelApply,
  };
}