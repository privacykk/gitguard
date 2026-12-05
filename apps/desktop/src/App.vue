<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  addRepository,
  applyIdentityConfig,
  cancelPush,
  confirmPush,
  getPendingPush,
  getSettings,
  inspectIdentityConfig,
  isDesktopAvailable,
  previewIdentityApply,
  listenOpenSettings,
  listenPushRequests,
  removeIdentity,
  removeRepository,
  saveIdentity,
  setAppMenu,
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
  type IdentityApplyPreview,
  type IdentityConfig,
  type PushConfirmation,
  type Settings,
} from "./api";
import AppSidebar from "./components/AppSidebar.vue";
import NoticeBanner from "./components/ui/NoticeBanner.vue";
import type { AppView } from "./navigation";
import {
  commandErrorCode,
  toCommandErrorHintKey,
  toCommandErrorMessageKey,
  type BindingModeCode,
  type IdentityStatusCode,
} from "./statusCodes";
import ApprovalView from "./views/ApprovalView.vue";
import AuditView from "./views/AuditView.vue";
import DashboardView from "./views/DashboardView.vue";
import IdentitiesView from "./views/IdentitiesView.vue";
import PoliciesView from "./views/PoliciesView.vue";
import RepositoriesView from "./views/RepositoriesView.vue";
import SettingsView from "./views/SettingsView.vue";

const { t, locale } = useI18n();

/** 确认成功提示的停留时长（毫秒），避免提示看起来像常驻状态。 */
const CONFIRMED_NOTICE_MS = 8000;

/** 侧边栏收起状态的本地记忆键；纯视觉偏好，不参与任何安全判断。 */
const SIDEBAR_STORAGE_KEY = "gitguard.sidebarCollapsed";

/** 浏览器里直接打开 Vite 时没有 Tauri 后端，此时页面只读。 */
const desktopAvailable = isDesktopAvailable();
const loading = ref(desktopAvailable);
const busy = ref(false);
/** 收起后侧边栏只留图标，给内容区让出宽度。 */
const sidebarCollapsed = ref(readSidebarCollapsed());

/** 当前页面与设置页的来源页；设置页据此实现 Esc 返回。 */
const view = ref<AppView>("dashboard");
const previousView = ref<AppView>("dashboard");

/** 当前的待确认请求；非空时界面提供确认入口。 */
const pending = ref<PushConfirmation | null>(null);
const appSettings = ref<Settings | null>(null);
/** 上一次确认是否已回给 CLI；为 true 时显示「原 git push 将继续」的提示。 */
const confirmed = ref(false);
/** 「确认超时时间已保存」提示；只有后端写入成功才置位，失败不谎报成功。 */
const timeoutSaved = ref(false);
/** 稳定错误码；同时用于提示文案、排查建议与诊断摘要。 */
const errorCode = ref<string | null>(null);
const errorKey = ref<string | null>(null);
const errorHintKey = ref<string | null>(null);

/**
 * 身份配置诊断结果（仓库 id → 结果）。
 *
 * 只存在内存里，切换仓库重新检测才刷新；这些结果只用于展示，
 * 不参与任何放行判断，也不写入配置。
 */
const identityConfigs = ref<Record<string, IdentityConfig>>({});
/** 「应用配置」的差异预览（仓库 id → 预览）；确认写入前只读。 */
const identityApplyPreviews = ref<Record<string, IdentityApplyPreview>>({});
/** 正在读取预览 / 正在写入的仓库 id；同一时间只允许一个 Git 写操作。 */
const previewingRepositoryId = ref<string | null>(null);
const applyingRepositoryId = ref<string | null>(null);
/** 正在检测的仓库 id；为空表示没有进行中的只读诊断。 */
const inspectingRepositoryId = ref<string | null>(null);

/** 顶部提示区是否需要占位：有任一提示时才渲染容器，避免空 div 留白。 */
const hasNotice = computed(
  () =>
    !desktopAvailable ||
    errorKey.value !== null ||
    confirmed.value ||
    (pending.value !== null && view.value !== "approval"),
);

let pollTimer: number | undefined;
let noticeTimer: number | undefined;
let stopListening: (() => void) | undefined;
let stopMenuListening: (() => void) | undefined;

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

/** 读取上次的收起状态；存储不可用时按展开处理。 */
function readSidebarCollapsed(): boolean {
  try {
    return window.localStorage.getItem(SIDEBAR_STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

/** 切换侧边栏展开/收起，并记住选择。 */
function toggleSidebar(): void {
  sidebarCollapsed.value = !sidebarCollapsed.value;
  try {
    window.localStorage.setItem(
      SIDEBAR_STORAGE_KEY,
      String(sidebarCollapsed.value),
    );
  } catch {
    // 存储不可用只影响下次打开的默认状态，不阻断当前操作。
  }
}

/**
 * 切换页面。
 *
 * 只有离开业务页面时才更新来源页，因此从设置页跳到确认页再回来不会丢失原位置。
 */
function navigate(next: AppView): void {
  if (next === view.value) {
    return;
  }
  if (view.value !== "settings") {
    previousView.value = view.value;
  }
  if (next !== "settings") {
    timeoutSaved.value = false;
  }
  view.value = next;
}

function openSettings(): void {
  navigate("settings");
}

function closeSettings(): void {
  const target =
    previousView.value === "settings" ? "dashboard" : previousView.value;
  navigate(target);
}

/** macOS 的 ⌘, 与其它系统的 Ctrl+, 同时接受，避免平台判断出错时快捷键失效。 */
function isSettingsShortcut(event: KeyboardEvent): boolean {
  return (
    (event.metaKey || event.ctrlKey) &&
    !event.altKey &&
    (event.key === "," || event.code === "Comma")
  );
}

function handleKeydown(event: KeyboardEvent): void {
  if (isSettingsShortcut(event)) {
    event.preventDefault();
    openSettings();
    return;
  }
  if (event.key === "Escape" && view.value === "settings") {
    event.preventDefault();
    closeSettings();
  }
}

/** 取回设置页数据；失败时由调用方决定是否展示错误。 */
async function loadSettings(): Promise<void> {
  appSettings.value = await getSettings();
  // 配置变更后旧诊断结果已经不代表当前配置，一律丢掉让用户重新检测。
  identityConfigs.value = {};
  identityApplyPreviews.value = {};
}

/**
 * 应用一次待确认请求。
 *
 * 新请求有时效性：无论用户停在哪一页都切到确认页；已处理的请求不改变当前页面。
 */
function applyPending(next: PushConfirmation | null): void {
  if (next !== null && next.requestId !== pending.value?.requestId) {
    confirmed.value = false;
    clearError();
    navigate("approval");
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

onMounted(async () => {
  window.addEventListener("keydown", handleKeydown);

  if (!desktopAvailable) {
    loading.value = false;
    return;
  }

  try {
    await Promise.all([refreshPending(), loadSettings()]);
  } catch (reason) {
    setError(reason);
  } finally {
    loading.value = false;
  }

  pollTimer = window.setInterval(() => {
    void refreshPending();
  }, 1000);

  try {
    stopListening = await listenPushRequests(applyPending);
  } catch {
    // 事件通道不可用时仍靠轮询，功能不受影响。
  }

  try {
    stopMenuListening = await listenOpenSettings(openSettings);
  } catch {
    // 菜单事件不可用时仍可用 ⌘, / Ctrl+, 打开设置。
  }
});

onUnmounted(() => {
  window.removeEventListener("keydown", handleKeydown);
  if (pollTimer !== undefined) {
    window.clearInterval(pollTimer);
  }
  if (noticeTimer !== undefined) {
    window.clearTimeout(noticeTimer);
  }
  stopListening?.();
  stopMenuListening?.();
});

/** 语言切换后重建原生菜单，让菜单栏与界面保持一致。 */
watch(
  locale,
  (value) => {
    if (!desktopAvailable) {
      return;
    }
    // 菜单只是展示层：重建失败不影响界面与任何安全判断。
    void setAppMenu(value).catch(() => undefined);
  },
  { immediate: true },
);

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

  busy.value = true;
  clearError();
  try {
    await confirmPush(current.requestId, confirmationText);
    showConfirmed();
    pending.value = null;
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
    await loadSettings().catch(() => undefined);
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

  busy.value = true;
  try {
    await cancelPush(current.requestId);
    pending.value = null;
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
    await refreshPending();
  }
}

/**
 * 批量重新安装 Hook（总览页的「重新安装」按钮）。
 *
 * 顺序执行而不是并发：每次 `add_repository` 都会改写 Hook 文件与配置，
 * 并发只会互相抢锁。全部跑完后只重载一次设置，避免 N 个仓库触发 N 次全量刷新。
 * 中间某一条失败不影响其余仓库，最终只把第一条失败原因报出来。
 */
async function handleReinstallHooks(
  targets: { path: string; enabled: boolean }[],
): Promise<void> {
  if (targets.length === 0) {
    return;
  }

  busy.value = true;
  clearError();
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
    await loadSettings().catch(() => undefined);
    busy.value = false;
  }

  if (failure !== null) {
    setError(failure);
  }
}

async function handleAddRepository(
  path: string,
  enabled: boolean,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await addRepository(path, enabled);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/**
 * 移除仓库登记并卸载 Hook。
 *
 * 后端先卸载 Hook、再删配置记录：卸载失败时回 `hook_uninstall_failed`
 * 并保留记录，这里只展示错误码，不自行把这一行从列表里去掉。
 */
async function handleRemoveRepository(repositoryId: string): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await removeRepository(repositoryId);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 修改「未登记的仓库是否需要推送确认」；不影响已登记仓库。 */
async function handleSetUnregisteredProtection(enabled: boolean): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setUnregisteredProtection(enabled);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

async function handleToggleProtection(
  repositoryId: string,
  enabled: boolean,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await toggleProtection(repositoryId, enabled);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

async function handleSaveTimeout(seconds: number): Promise<void> {
  busy.value = true;
  clearError();
  timeoutSaved.value = false;
  try {
    await setConfirmationTimeout(seconds);
    // 只有命令成功返回才提示「已保存」；失败时由错误提示接管。
    timeoutSaved.value = true;
    await loadSettings().catch(() => undefined);
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 开关紧急禁用：开启后策略层拒绝所有 push。 */
async function handleSetEmergency(enabled: boolean): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setEmergencyPushDisabled(enabled);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 新增/更新身份：`identityId` 为 null 时新建。 */
async function handleSaveIdentity(
  identityId: string | null,
  label: string,
  name: string,
  email: string,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await saveIdentity(identityId, label, name, email);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/**
 * 删除身份；被引用或它是默认身份时必须带上接替者。
 *
 * 后端拒绝时回 `identity_in_use`，这里只把错误码展示给用户，
 * 不自行去掉引用（那样等于隔空改绑定）。
 */
async function handleRemoveIdentity(
  identityId: string,
  replacementId: string | null,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await removeIdentity(identityId, replacementId);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 启用 / 停用身份；停用默认身份会被后端拒，需先换一个默认。 */
async function handleSetIdentityStatus(
  identityId: string,
  status: IdentityStatusCode,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setIdentityStatus(identityId, status);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 设置（`identityId` 为 null 时取消）全局默认身份；不回写任何仓库绑定。 */
async function handleSetDefaultIdentity(
  identityId: string | null,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setDefaultIdentity(identityId);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

async function handleSetIdentityDenied(
  identityId: string,
  denied: boolean,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setIdentityDenied(identityId, denied);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/** 一次落下绑定模式与目标身份；只改配置，不写仓库的 Git 配置。 */
async function handleSetRepoBinding(
  repositoryId: string,
  mode: BindingModeCode,
  identityId: string | null,
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setRepoBinding(repositoryId, mode, identityId);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

/**
 * 只读诊断一个仓库的身份配置。
 *
 * 后端不写 Git 配置、不做网络探测；失败只弹错误提示，不影响任何开关。
 */
async function handleInspectIdentityConfig(
  repositoryId: string,
): Promise<void> {
  if (inspectingRepositoryId.value !== null) {
    return;
  }
  inspectingRepositoryId.value = repositoryId;
  clearError();
  try {
    const config = await inspectIdentityConfig(repositoryId);
    identityConfigs.value = {
      ...identityConfigs.value,
      [repositoryId]: config,
    };
  } catch (reason) {
    setError(reason);
  } finally {
    inspectingRepositoryId.value = null;
  }
}

/**
 * 只读预览「应用配置」：显示目标层、改前 / 改后值与环境变量提醒。
 *
 * 预览本身不写任何 Git 配置；失败只弹错误提示。
 */
async function handlePreviewIdentityApply(repositoryId: string): Promise<void> {
  if (previewingRepositoryId.value !== null || applyingRepositoryId.value !== null) {
    return;
  }
  previewingRepositoryId.value = repositoryId;
  clearError();
  try {
    const preview = await previewIdentityApply(repositoryId);
    identityApplyPreviews.value = {
      ...identityApplyPreviews.value,
      [repositoryId]: preview,
    };
  } catch (reason) {
    setError(reason);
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
async function handleApplyIdentityConfig(repositoryId: string): Promise<void> {
  if (
    applyingRepositoryId.value !== null ||
    previewingRepositoryId.value !== null ||
    identityApplyPreviews.value[repositoryId] === undefined
  ) {
    return;
  }
  applyingRepositoryId.value = repositoryId;
  clearError();
  try {
    const preview = await applyIdentityConfig(repositoryId);
    identityApplyPreviews.value = {
      ...identityApplyPreviews.value,
      [repositoryId]: preview,
    };
    await loadSettings();
    identityApplyPreviews.value = { [repositoryId]: preview };
  } catch (reason) {
    setError(reason);
  } finally {
    applyingRepositoryId.value = null;
  }
}

/** 取消预览：只丢弃本地展示，不影响任何配置。 */
function handleCancelIdentityApply(repositoryId: string): void {
  const next = { ...identityApplyPreviews.value };
  delete next[repositoryId];
  identityApplyPreviews.value = next;
}

async function handleSetBranchRules(
  repositoryId: string,
  rules: BranchRule[],
): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await setBranchRules(repositoryId, rules);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}

async function handleSyncRemotes(repositoryId: string): Promise<void> {
  busy.value = true;
  clearError();
  try {
    await syncRemotes(repositoryId);
    await loadSettings();
  } catch (reason) {
    setError(reason);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="flex h-screen overflow-hidden bg-canvas text-ink">
    <AppSidebar
      :current="view"
      :pending="pending !== null"
      :collapsed="sidebarCollapsed"
      @navigate="navigate"
      @toggle-collapse="toggleSidebar"
    />

    <main class="min-w-0 flex-1 overflow-y-auto">
      <div class="mx-auto w-full max-w-7xl px-6 py-7 lg:px-10">
        <div
          v-if="hasNotice"
          class="mb-4 grid gap-2"
        >
          <NoticeBanner
            v-if="!desktopAvailable"
            type="info"
            :description="t('app.desktopUnavailable')"
          />

          <NoticeBanner
            v-if="errorKey"
            type="error"
            :description="t(errorKey)"
            :hint="errorHintKey ? t(errorHintKey) : undefined"
          />
          <NoticeBanner
            v-else-if="confirmed"
            type="success"
            :description="t('push.confirmed')"
          />

          <NoticeBanner
            v-if="pending && view !== 'approval'"
            type="warning"
            :title="t('approval.pendingTitle')"
            :description="t('approval.pendingBody')"
            data-pending-banner
          >
            <template #action>
              <el-button
                size="small"
                @click="navigate('approval')"
              >
                {{ t("approval.goToApproval") }}
              </el-button>
            </template>
          </NoticeBanner>
        </div>

        <el-skeleton
          v-if="loading"
          :rows="6"
          animated
        />
        <template v-else>
          <DashboardView
            v-if="view === 'dashboard'"
            :settings="appSettings"
            :pending="pending"
            :desktop-available="desktopAvailable"
            @navigate="navigate"
            @reinstall="handleReinstallHooks"
          />
          <IdentitiesView
            v-else-if="view === 'identities'"
            :settings="appSettings"
            :busy="busy"
            @save-identity="handleSaveIdentity"
            @remove-identity="handleRemoveIdentity"
            @set-denied="handleSetIdentityDenied"
            @set-status="handleSetIdentityStatus"
            @set-default="handleSetDefaultIdentity"
          />
          <RepositoriesView
            v-else-if="view === 'repositories'"
            :settings="appSettings"
            :busy="busy"
            @add="handleAddRepository"
            @toggle="handleToggleProtection"
            @remove="handleRemoveRepository"
            @failed="setError"
          />
          <PoliciesView
            v-else-if="view === 'policies'"
            :settings="appSettings"
            :busy="busy"
            :identity-configs="identityConfigs"
            :inspecting-repository-id="inspectingRepositoryId"
            :identity-apply-previews="identityApplyPreviews"
            :previewing-repository-id="previewingRepositoryId"
            :applying-repository-id="applyingRepositoryId"
            @set-unregistered-protection="handleSetUnregisteredProtection"
            @set-emergency="handleSetEmergency"
            @set-identity-denied="handleSetIdentityDenied"
            @set-binding="handleSetRepoBinding"
            @set-branch-rules="handleSetBranchRules"
            @sync-remotes="handleSyncRemotes"
            @inspect-identity-config="handleInspectIdentityConfig"
            @preview-identity-apply="handlePreviewIdentityApply"
            @apply-identity-config="handleApplyIdentityConfig"
            @cancel-identity-apply="handleCancelIdentityApply"
            @navigate="navigate"
          />
          <ApprovalView
            v-else-if="view === 'approval'"
            :pending="pending"
            :busy="busy"
            :desktop-available="desktopAvailable"
            @confirm="handleConfirm"
            @cancel="handleCancel"
            @navigate="navigate"
          />
          <AuditView
            v-else-if="view === 'audit'"
            :desktop-available="desktopAvailable"
            :last-error-code="errorCode"
          />
          <SettingsView
            v-else
            :settings="appSettings"
            :busy="busy"
            :timeout-saved="timeoutSaved"
            @save-timeout="handleSaveTimeout"
            @close="closeSettings"
          />
        </template>
      </div>
    </main>
  </div>
</template>
