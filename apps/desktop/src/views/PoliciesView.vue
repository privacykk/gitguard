<script setup lang="ts">
/**
 * 安全策略：登记紧急开关、禁止身份，以及每个仓库的身份绑定 / 分支规则 / remote 快照。
 *
 * 页面上的每个控件只是提交请求；放行决定始终由 Rust 策略层按固定优先级做出
 * （见 `gitguard-policy`），界面状态不构成安全控制。
 * 「配置生效检测」是只读诊断：不写 Git 配置、不做网络探测，也不参与任何放行判断。
 *
 * 各区块的模板与其局部状态在 `components/policies/` 下；本文件只做页面装配、
 * 跨区块状态（设置、忙碌标记、诊断结果）与事件转发。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type {
  BranchRule,
  IdentityApplyPreview,
  IdentityConfig,
  Settings,
} from "../api";
import PolicyChannelCard from "../components/policies/PolicyChannelCard.vue";
import PolicyDeniedCard from "../components/policies/PolicyDeniedCard.vue";
import PolicyEmergencyCard from "../components/policies/PolicyEmergencyCard.vue";
import PolicyGlobalCard from "../components/policies/PolicyGlobalCard.vue";
import PolicyOrderCard from "../components/policies/PolicyOrderCard.vue";
import PolicyRepositorySection from "../components/policies/PolicyRepositorySection.vue";
import CardGrid from "../components/ui/CardGrid.vue";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import SurfaceCard from "../components/ui/SurfaceCard.vue";
import type { AppView } from "../navigation";
import type { BindingModeCode } from "../statusCodes";

const props = defineProps<{
  settings: Settings | null;
  busy: boolean;
  /** 已取回的诊断结果（仓库 id → 结果）；没有结果的仓库不展示任何结论。 */
  identityConfigs: Record<string, IdentityConfig>;
  /** 正在检测的仓库 id；同一时间只允许一个读取，避免堆叠 Git 子进程。 */
  inspectingRepositoryId: string | null;
  /** 「应用配置」的差异预览（仓库 id → 预览）；只读，确认前不写 Git 配置。 */
  identityApplyPreviews: Record<string, IdentityApplyPreview>;
  previewingRepositoryId: string | null;
  applyingRepositoryId: string | null;
}>();

const emit = defineEmits<{
  setUnregisteredProtection: [enabled: boolean];
  setEmergency: [enabled: boolean];
  setIdentityDenied: [identityId: string, denied: boolean];
  setBinding: [
    repositoryId: string,
    mode: BindingModeCode,
    identityId: string | null,
  ];
  setBranchRules: [repositoryId: string, rules: BranchRule[]];
  syncRemotes: [repositoryId: string];
  inspectIdentityConfig: [repositoryId: string];
  previewIdentityApply: [repositoryId: string];
  applyIdentityConfig: [repositoryId: string];
  cancelIdentityApply: [repositoryId: string];
  navigate: [view: AppView];
}>();

const { t } = useI18n();

const repositories = computed(() => props.settings?.repositories ?? []);
const identities = computed(() => props.settings?.identities ?? []);
/** 设置没取到时开关状态是「未知」，不能显示成「关闭」再让人点。 */
const settingsReady = computed(() => props.settings !== null);
const unregisteredProtection = computed(
  () =>
    props.settings?.global.requireConfirmationForUnregisteredRepositories ??
    false,
);
const emergencyDisabled = computed(
  () => props.settings?.global.emergencyPushDisabled ?? false,
);

function handleSetUnregisteredProtection(enabled: boolean): void {
  emit("setUnregisteredProtection", enabled);
}

function handleSetEmergency(enabled: boolean): void {
  emit("setEmergency", enabled);
}

function handleSetIdentityDenied(identityId: string, denied: boolean): void {
  emit("setIdentityDenied", identityId, denied);
}

function handleSetBinding(
  repositoryId: string,
  mode: BindingModeCode,
  identityId: string | null,
): void {
  emit("setBinding", repositoryId, mode, identityId);
}

function handleSetBranchRules(
  repositoryId: string,
  rules: BranchRule[],
): void {
  emit("setBranchRules", repositoryId, rules);
}

function handleSyncRemotes(repositoryId: string): void {
  emit("syncRemotes", repositoryId);
}

function handleInspectIdentityConfig(repositoryId: string): void {
  emit("inspectIdentityConfig", repositoryId);
}

function handlePreviewIdentityApply(repositoryId: string): void {
  emit("previewIdentityApply", repositoryId);
}

function handleApplyIdentityConfig(repositoryId: string): void {
  emit("applyIdentityConfig", repositoryId);
}

function handleCancelIdentityApply(repositoryId: string): void {
  emit("cancelIdentityApply", repositoryId);
}

function handleNavigate(view: AppView): void {
  emit("navigate", view);
}
</script>

<template>
  <section aria-labelledby="policies-title">
    <PageHeader
      title-id="policies-title"
      :title="t('policies.title')"
      :subtitle="t('policies.subtitle')"
    />

    <NoticeBanner
      v-if="!settingsReady"
      type="warning"
      :description="t('common.loadFailed')"
      class="mb-4"
    />
    <NoticeBanner
      v-else-if="emergencyDisabled"
      type="error"
      :title="t('policies.emergencyLabel')"
      :description="t('policies.emergencyHint')"
      class="mb-4"
      data-emergency-banner
    />

    <CardGrid min="24rem">
      <PolicyGlobalCard
        :enabled="unregisteredProtection"
        :busy="busy"
        :ready="settingsReady"
        @set="handleSetUnregisteredProtection"
      />

      <PolicyEmergencyCard
        :enabled="emergencyDisabled"
        :busy="busy"
        :ready="settingsReady"
        @set="handleSetEmergency"
      />

      <PolicyOrderCard />

      <PolicyDeniedCard
        :identities="identities"
        :busy="busy"
        @deny="handleSetIdentityDenied"
        @navigate="handleNavigate"
      />

      <SurfaceCard
        :title="t('policies.repoRulesTitle')"
        :description="t('policies.repoRulesHint')"
      >
        <div
          v-if="repositories.length > 0"
          class="grid gap-4"
        >
          <PolicyRepositorySection
            v-for="repository in repositories"
            :key="repository.repositoryId"
            :repository="repository"
            :config="identityConfigs[repository.repositoryId] ?? null"
            :identities="identities"
            :busy="busy"
            :inspecting-repository-id="inspectingRepositoryId"
            :preview="identityApplyPreviews[repository.repositoryId] ?? null"
            :previewing-repository-id="previewingRepositoryId"
            :applying-repository-id="applyingRepositoryId"
            @set-binding="handleSetBinding"
            @save-branch-rules="handleSetBranchRules"
            @sync-remotes="handleSyncRemotes"
            @inspect="handleInspectIdentityConfig"
            @preview-apply="handlePreviewIdentityApply"
            @apply-identity="handleApplyIdentityConfig"
            @cancel-apply="handleCancelIdentityApply"
          />
        </div>
        <p
          v-else
          class="m-0 text-meta text-ink-muted"
        >
          {{ t("policies.repoRulesEmpty") }}
        </p>
      </SurfaceCard>

      <PolicyChannelCard @navigate="handleNavigate" />
    </CardGrid>
  </section>
</template>