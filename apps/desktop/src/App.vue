<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  getSettings,
  isDesktopAvailable,
  listenOpenSettings,
  setAppMenu,
  type Settings,
} from "./api";
import AppSidebar from "./components/AppSidebar.vue";
import NoticeBanner from "./components/ui/NoticeBanner.vue";
import { useCommandFeedback } from "./composables/useCommandFeedback";
import { useIdentityPanel } from "./composables/useIdentityPanel";
import { useNavigation } from "./composables/useNavigation";
import { usePushFlow } from "./composables/usePushFlow";
import { useSettingsMutations } from "./composables/useSettingsMutations";
import ApprovalView from "./views/ApprovalView.vue";
import AuditView from "./views/AuditView.vue";
import DashboardView from "./views/DashboardView.vue";
import IdentitiesView from "./views/IdentitiesView.vue";
import PoliciesView from "./views/PoliciesView.vue";
import RepositoriesView from "./views/RepositoriesView.vue";
import SettingsView from "./views/SettingsView.vue";

const { t, locale } = useI18n();

/** 浏览器里直接打开 Vite 时没有 Tauri 后端，此时页面只读。 */
const desktopAvailable = isDesktopAvailable();
const loading = ref(desktopAvailable);
const busy = ref(false);
const appSettings = ref<Settings | null>(null);

const { errorCode, errorKey, errorHintKey, setError, clearError } =
  useCommandFeedback();
const {
  view,
  sidebarCollapsed,
  timeoutSaved,
  navigate,
  openSettings,
  closeSettings,
  toggleSidebar,
} = useNavigation();

const {
  identityConfigs,
  identityApplyPreviews,
  inspectingRepositoryId,
  previewingRepositoryId,
  applyingRepositoryId,
  reset: resetIdentityPanel,
  inspect: handleInspectIdentityConfig,
  previewApply: handlePreviewIdentityApply,
  apply: handleApplyIdentityConfig,
  cancelApply: handleCancelIdentityApply,
} = useIdentityPanel({ clearError, setError, loadSettings: () => loadSettings() });

const {
  pending,
  confirmed,
  refreshPending,
  handleConfirm,
  handleCancel,
  startPolling,
  listenForPushRequests,
} = usePushFlow({
  desktopAvailable,
  busy,
  navigate,
  clearError,
  setError,
  loadSettings: () => loadSettings(),
});

const {
  reinstallHooks: handleReinstallHooks,
  add: handleAddRepository,
  remove: handleRemoveRepository,
  toggle: handleToggleProtection,
  setUnregistered: handleSetUnregisteredProtection,
  saveTimeout: handleSaveTimeout,
  setEmergency: handleSetEmergency,
  save: handleSaveIdentity,
  removeIdentityById: handleRemoveIdentity,
  setIdentityStatusById: handleSetIdentityStatus,
  setDefault: handleSetDefaultIdentity,
  setDenied: handleSetIdentityDenied,
  setBinding: handleSetRepoBinding,
  saveBranchRules: handleSetBranchRules,
  syncRepositoryRemotes: handleSyncRemotes,
} = useSettingsMutations({
  busy,
  timeoutSaved,
  clearError,
  setError,
  loadSettings: () => loadSettings(),
});

/** 顶部提示区是否需要占位：有任一提示时才渲染容器，避免空 div 留白。 */
const hasNotice = computed(
  () =>
    !desktopAvailable ||
    errorKey.value !== null ||
    confirmed.value ||
    (pending.value !== null && view.value !== "approval"),
);

let stopMenuListening: (() => void) | undefined;

/** 取回设置页数据；失败时由调用方决定是否展示错误。 */
async function loadSettings(): Promise<void> {
  appSettings.value = await getSettings();
  // 配置变更后旧诊断结果已经不代表当前配置，一律丢掉让用户重新检测。
  resetIdentityPanel();
}

onMounted(async () => {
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

  startPolling();
  await listenForPushRequests();

  try {
    stopMenuListening = await listenOpenSettings(openSettings);
  } catch {
    // 菜单事件不可用时仍可用 ⌘, / Ctrl+, 打开设置。
  }
});

onUnmounted(() => {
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
