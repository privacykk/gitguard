import type { Ref } from "vue";

import {
  addRepository,
  removeIdentity,
  removeRepository,
  saveIdentity,
  setBranchRules,
  setConfirmationTimeout,
  setDefaultIdentity,
  setEmergencyPushDisabled,
  setIdentityDenied,
  setIdentityStatus,
  setRepoBinding,
  setUnregisteredProtection,
  syncRemotes,
  toggleProtection,
  type BranchRule,
} from "../api";
import type { BindingModeCode, IdentityStatusCode } from "../statusCodes";

interface SettingsMutationsDeps {
  busy: Ref<boolean>;
  timeoutSaved: Ref<boolean>;
  clearError: () => void;
  setError: (reason: unknown) => void;
  loadSettings: () => Promise<void>;
}

/**
 * 会写配置 / Hook 的命令入口。
 *
 * 统一「置忙 → 清旧错误 → 执行 → 重载设置 → 收起忙碌」的顺序；只有命令成功
 * 才重载设置，失败只展示稳定错误码。这里不判断策略，也不自行推断后端状态。
 */
export function useSettingsMutations(deps: SettingsMutationsDeps) {
  /** 执行一次写命令并重载设置；失败时只展示错误，不给界面留下「已成功」的假象。 */
  async function run(action: () => Promise<void>): Promise<void> {
    deps.busy.value = true;
    deps.clearError();
    try {
      await action();
      await deps.loadSettings();
    } catch (reason) {
      deps.setError(reason);
    } finally {
      deps.busy.value = false;
    }
  }

  /**
   * 批量重新安装 Hook（总览页的「重新安装」按钮）。
   *
   * 顺序执行而不是并发：每次 `add_repository` 都会改写 Hook 文件与配置，
   * 并发只会互相抢锁。全部跑完后只重载一次设置，避免 N 个仓库触发 N 次全量刷新。
   * 中间某一条失败不影响其余仓库，最终只把第一条失败原因报出来。
   */
  async function reinstallHooks(
    targets: { path: string; enabled: boolean }[],
  ): Promise<void> {
    if (targets.length === 0) {
      return;
    }

    deps.busy.value = true;
    deps.clearError();
    let failure: unknown = null;
    try {
      for (const target of targets) {
        try {
          await addRepository(target.path, target.enabled);
        } catch (reason) {
          failure ??= reason;
        }
      }
    } finally {
      await deps.loadSettings().catch(() => undefined);
      deps.busy.value = false;
    }

    if (failure !== null) {
      deps.setError(failure);
    }
  }

  async function add(path: string, enabled: boolean): Promise<void> {
    await run(async () => {
      await addRepository(path, enabled);
    });
  }

  /**
   * 移除仓库登记并卸载 Hook。
   *
   * 后端先卸载 Hook、再删配置记录：卸载失败时回 `hook_uninstall_failed`
   * 并保留记录，这里只展示错误码，不自行把这一行从列表里去掉。
   */
  async function remove(repositoryId: string): Promise<void> {
    await run(() => removeRepository(repositoryId));
  }

  async function toggle(repositoryId: string, enabled: boolean): Promise<void> {
    await run(() => toggleProtection(repositoryId, enabled));
  }

  /** 修改「未登记的仓库是否需要推送确认」；不影响已登记仓库。 */
  async function setUnregistered(enabled: boolean): Promise<void> {
    await run(() => setUnregisteredProtection(enabled));
  }

  async function saveTimeout(seconds: number): Promise<void> {
    deps.busy.value = true;
    deps.clearError();
    deps.timeoutSaved.value = false;
    try {
      await setConfirmationTimeout(seconds);
      // 只有命令成功返回才提示「已保存」；失败时由错误提示接管。
      deps.timeoutSaved.value = true;
      await deps.loadSettings().catch(() => undefined);
    } catch (reason) {
      deps.setError(reason);
    } finally {
      deps.busy.value = false;
    }
  }

  /** 开关紧急禁用：开启后策略层拒绝所有 push。 */
  async function setEmergency(enabled: boolean): Promise<void> {
    await run(() => setEmergencyPushDisabled(enabled));
  }

  /** 新增/更新身份：`identityId` 为 null 时新建。 */
  async function save(
    identityId: string | null,
    label: string,
    name: string,
    email: string,
  ): Promise<void> {
    await run(async () => {
      await saveIdentity(identityId, label, name, email);
    });
  }

  /**
   * 删除身份；被引用或它是默认身份时必须带上接替者。
   *
   * 后端拒绝时回 `identity_in_use`，这里只把错误码展示给用户，
   * 不自行去掉引用（那样等于隔空改绑定）。
   */
  async function removeIdentityById(
    identityId: string,
    replacementId: string | null,
  ): Promise<void> {
    await run(() => removeIdentity(identityId, replacementId));
  }

  /** 启用 / 停用身份；停用默认身份会被后端拒，需先换一个默认。 */
  async function setIdentityStatusById(
    identityId: string,
    status: IdentityStatusCode,
  ): Promise<void> {
    await run(() => setIdentityStatus(identityId, status));
  }

  /** 设置（`identityId` 为 null 时取消）全局默认身份；不回写任何仓库绑定。 */
  async function setDefault(identityId: string | null): Promise<void> {
    await run(() => setDefaultIdentity(identityId));
  }

  async function setDenied(identityId: string, denied: boolean): Promise<void> {
    await run(() => setIdentityDenied(identityId, denied));
  }

  /** 一次落下绑定模式与目标身份；只改配置，不写仓库的 Git 配置。 */
  async function setBinding(
    repositoryId: string,
    mode: BindingModeCode,
    identityId: string | null,
  ): Promise<void> {
    await run(() => setRepoBinding(repositoryId, mode, identityId));
  }

  async function saveBranchRules(
    repositoryId: string,
    rules: BranchRule[],
  ): Promise<void> {
    await run(() => setBranchRules(repositoryId, rules));
  }

  async function syncRepositoryRemotes(repositoryId: string): Promise<void> {
    await run(() => syncRemotes(repositoryId));
  }

  return {
    reinstallHooks,
    add,
    remove,
    toggle,
    setUnregistered,
    saveTimeout,
    setEmergency,
    save,
    removeIdentityById,
    setIdentityStatusById,
    setDefault,
    setDenied,
    setBinding,
    saveBranchRules,
    syncRepositoryRemotes,
  };
}