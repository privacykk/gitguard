<script setup lang="ts">
/**
 * 安全策略：登记紧急开关、禁止身份，以及每个仓库的身份绑定 / 分支规则 / remote 快照。
 *
 * 页面上的每个控件只是提交请求；放行决定始终由 Rust 策略层按固定优先级做出
 * （见 `gitguard-policy`），界面状态不构成安全控制。
 * 「配置生效检测」是只读诊断：不写 Git 配置、不做网络探测，也不参与任何放行判断。
 */
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type {
  BranchRule,
  IdentityConfig,
  IdentityFields,
  RepositorySettings,
  Settings,
} from "../api";
import BranchRulesEditor from "../components/ui/BranchRulesEditor.vue";
import CardGrid from "../components/ui/CardGrid.vue";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import PathText from "../components/ui/PathText.vue";
import SettingRow from "../components/ui/SettingRow.vue";
import StatusTag from "../components/ui/StatusTag.vue";
import StepList from "../components/ui/StepList.vue";
import SurfaceCard from "../components/ui/SurfaceCard.vue";
import {
  isBindingModeCode,
  toGitConfigScopeMessageKey,
  toIdentityConfigStatusMessageKey,
  toIdentityConfigStatusTone,
  toRepoIdentityStatusMessageKey,
  toRepoIdentityStatusTone,
  type BindingModeCode,
} from "../statusCodes";
import type { IdentityApplyPreview } from "../api";
import type { AppView } from "../navigation";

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

const orderSteps = computed(() => [
  t("policies.orderStep1"),
  t("policies.orderStep2"),
  t("policies.orderStep3"),
  t("policies.orderStep4"),
  t("policies.orderStep5"),
  t("policies.orderStep6"),
]);

/** 只有已启用的身份可以被新绑定选中；停用身份不能静默接管。 */
const bindableIdentities = computed(() =>
  identities.value.filter((identity) => identity.status === "active"),
);

/** 本地记住「刚刚切到显式模式但还没选目标」的草稿，仅供下拉框回显。 */
const bindingDrafts = ref<Record<string, string>>({});

/**
 * 仓库行：登记信息 + 已取回的诊断结果。
 *
 * 没取到结果时给的是「无法判断」的稳定码文案，绝不默认成「与 Git 一致」。
 */
const repoRows = computed(() =>
  repositories.value.map((repository: RepositorySettings) => {
    const config: IdentityConfig | null =
      props.identityConfigs[repository.repositoryId] ?? null;
    return {
      ...repository,
      config,
      inspectStatusKey: toIdentityConfigStatusMessageKey(config?.status),
      inspectTone: toIdentityConfigStatusTone(config?.status),
    };
  }),
);

/** 分支规则内容签名：变化时让编辑器重新挂载，草稿从最新配置初始化。 */
function rulesKey(repositoryId: string, rules: BranchRule[]): string {
  const encoded = rules
    .map((rule) => `${rule.pattern}:${rule.decision}`)
    .join("|");
  return `${repositoryId}#${encoded}`;
}

function requestUnregisteredProtection(enabled: string | number | boolean): void {
  if (typeof enabled !== "boolean") {
    return;
  }
  emit("setUnregisteredProtection", enabled);
}

function requestEmergency(enabled: string | number | boolean): void {
  if (typeof enabled !== "boolean") {
    return;
  }
  emit("setEmergency", enabled);
}

function requestDenied(identityId: string, denied: string | number | boolean): void {
  if (typeof denied !== "boolean") {
    return;
  }
  emit("setIdentityDenied", identityId, denied);
}

/**
 * 切换绑定模式。
 *
 * `inherit` 直接清空绑定回到跟随全局默认；`explicit` 必须带一个目标身份，
 * 没有可用身份时后端会拒，所以下拉框里直接禁掉这个选项（见模板）。
 */
function requestMode(
  repositoryId: string,
  currentIdentityId: string | null,
  value: unknown,
): void {
  if (!isBindingModeCode(value)) {
    return;
  }
  if (value === "inherit") {
    bindingDrafts.value = { ...bindingDrafts.value, [repositoryId]: "" };
    emit("setBinding", repositoryId, "inherit", null);
    return;
  }
  const target = currentIdentityId ?? bindableIdentities.value[0]?.identityId;
  if (target === undefined) {
    return;
  }
  bindingDrafts.value = { ...bindingDrafts.value, [repositoryId]: target };
  emit("setBinding", repositoryId, "explicit", target);
}

/** 显式模式下换一个绑定身份；空值不构成一次写入。 */
function requestTarget(repositoryId: string, value: unknown): void {
  if (typeof value !== "string" || value === "") {
    return;
  }
  bindingDrafts.value = { ...bindingDrafts.value, [repositoryId]: value };
  emit("setBinding", repositoryId, "explicit", value);
}

function draftOf(repositoryId: string): string | null {
  return bindingDrafts.value[repositoryId] ?? null;
}

function requestSaveRules(repositoryId: string, rules: BranchRule[]): void {
  emit("setBranchRules", repositoryId, rules);
}

/** 把一组 name / email 拼成可读文本；缺字段时只写「无」，不补造值。 */
function formatIdentity(fields: IdentityFields | null): string {
  if (fields === null) {
    return t("common.none");
  }
  const name =
    fields.name === null || fields.name === "" ? t("common.none") : fields.name;
  const email =
    fields.email === null || fields.email === "" ? t("common.none") : fields.email;
  return `${name} <${email}>`;
}

/**
 * 「应用配置」按钮是否可用：没有生效身份（未绑定 / 绑定失效）时直接禁用，
 * 避免点了才报错；未知状态允许尝试，由后端给出稳定原因码。
 */
function applyDisabled(repositoryId: string, identityStatus: string): boolean {
  return (
    props.busy ||
    props.previewingRepositoryId !== null ||
    props.applyingRepositoryId !== null ||
    identityStatus === "unbound" ||
    identityStatus === "binding_broken"
  );
}

/** 本地当前值的展示：两个键都没有配置时显示「未配置」。 */
function formatLocalIdentity(preview: IdentityApplyPreview): string {
  if (preview.localName === null && preview.localEmail === null) {
    return t("policies.applyNotConfigured");
  }
  return `${preview.localName ?? "—"} <${preview.localEmail ?? "—"}>`;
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
      <SurfaceCard
        :title="t('policies.globalTitle')"
        :description="t('policies.globalHint')"
      >
        <SettingRow :label="t('policies.unregisteredProtection')">
          <div class="flex items-center gap-2">
            <span
              v-if="!settingsReady"
              class="text-caption text-ink-subtle"
            >
              {{ t("common.unknown") }}
            </span>
            <el-switch
              :model-value="unregisteredProtection"
              :disabled="busy || !settingsReady"
              :aria-label="t('policies.unregisteredProtection')"
              data-unregistered-switch
              @update:model-value="requestUnregisteredProtection"
            />
          </div>
        </SettingRow>
      </SurfaceCard>

      <SurfaceCard :title="t('policies.emergencyTitle')">
        <SettingRow
          :label="t('policies.emergencyLabel')"
          :hint="t('policies.emergencyHint')"
        >
          <el-switch
            :model-value="emergencyDisabled"
            :disabled="busy || !settingsReady"
            :aria-label="t('policies.emergencyLabel')"
            data-emergency-switch
            @update:model-value="requestEmergency"
          />
        </SettingRow>
      </SurfaceCard>

      <SurfaceCard :title="t('policies.orderTitle')">
        <StepList :steps="orderSteps" />
      </SurfaceCard>

      <SurfaceCard
        :title="t('policies.denyTitle')"
        :description="t('policies.denyHint')"
      >
        <ul
          v-if="identities.length > 0"
          class="m-0 list-none p-0"
        >
          <li
            v-for="identity in identities"
            :key="identity.identityId"
            data-deny-row
          >
            <SettingRow :label="identity.label || identity.name">
              <el-switch
                :model-value="identity.denied"
                :disabled="busy"
                :aria-label="t('policies.denyLabel')"
                data-deny-switch
                @update:model-value="requestDenied(identity.identityId, $event)"
              />
            </SettingRow>
          </li>
        </ul>
        <p
          v-else
          class="m-0 text-meta text-ink-muted"
        >
          {{ t("policies.denyEmpty") }}
        </p>
        <template #actions>
          <el-button
            size="small"
            @click="emit('navigate', 'identities')"
          >
            {{ t("policies.goToIdentities") }}
          </el-button>
        </template>
      </SurfaceCard>

      <SurfaceCard
        :title="t('policies.repoRulesTitle')"
        :description="t('policies.repoRulesHint')"
      >
        <div
          v-if="repoRows.length > 0"
          class="grid gap-4"
        >
          <div
            v-for="repository in repoRows"
            :key="repository.repositoryId"
            class="grid gap-3 border-b border-line pb-4 last:border-b-0 last:pb-0"
            data-repo-policy
          >
            <p class="m-0 truncate text-sm font-medium text-ink">
              <PathText :path="repository.canonicalPath" />
            </p>

            <div
              class="grid gap-2"
              data-repo-binding
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <p class="m-0 text-meta font-medium text-ink">
                  {{ t("policies.boundIdentity") }}
                </p>
                <StatusTag
                  :label="t(toRepoIdentityStatusMessageKey(repository.identityStatus))"
                  :tone="toRepoIdentityStatusTone(repository.identityStatus)"
                  data-repo-identity-status
                />
              </div>
              <div class="flex flex-wrap items-end gap-2">
                <label
                  class="grid min-w-44 flex-1 gap-1"
                  :for="`bind-mode-${repository.repositoryId}`"
                >
                  <span class="text-caption text-ink-muted">
                    {{ t("policies.bindingModeLabel") }}
                  </span>
                  <el-select
                    :id="`bind-mode-${repository.repositoryId}`"
                    :model-value="repository.bindingMode"
                    :disabled="busy"
                    class="w-full"
                    data-bind-mode
                    @update:model-value="requestMode(repository.repositoryId, repository.boundIdentityId, $event)"
                  >
                    <el-option
                      :label="t('bindingMode.inherit')"
                      value="inherit"
                    />
                    <el-option
                      :label="t('bindingMode.explicit')"
                      value="explicit"
                      :disabled="repository.bindingMode !== 'explicit' && bindableIdentities.length === 0"
                    />
                  </el-select>
                </label>
                <label
                  v-if="repository.bindingMode === 'explicit'"
                  class="grid min-w-44 flex-1 gap-1"
                  :for="`bind-target-${repository.repositoryId}`"
                >
                  <span class="text-caption text-ink-muted">
                    {{ t("policies.bindTargetLabel") }}
                  </span>
                  <el-select
                    :id="`bind-target-${repository.repositoryId}`"
                    :model-value="repository.boundIdentityId ?? draftOf(repository.repositoryId) ?? ''"
                    :placeholder="t('policies.noBoundIdentity')"
                    :disabled="busy"
                    class="w-full"
                    data-bind-target
                    @update:model-value="requestTarget(repository.repositoryId, $event)"
                  >
                    <el-option
                      v-for="identity in identities"
                      :key="identity.identityId"
                      :label="`${identity.label || identity.name} <${identity.email}>`"
                      :value="identity.identityId"
                      :disabled="identity.status !== 'active'"
                      :data-bind-identity="identity.identityId"
                    />
                  </el-select>
                </label>
              </div>
              <p
                v-if="repository.identityStatus === 'binding_broken'"
                class="m-0 text-caption leading-relaxed text-ink-muted"
                data-binding-broken
              >
                {{ t("policies.identityStatusBrokenHint") }}
              </p>
            </div>

            <div
              class="grid gap-2 rounded-lg border border-line bg-canvas/40 p-3"
              data-identity-inspect
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <p class="m-0 text-meta font-medium text-ink">
                  {{ t("policies.inspectTitle") }}
                </p>
                <el-button
                  size="small"
                  :disabled="busy || inspectingRepositoryId !== null"
                  :loading="inspectingRepositoryId === repository.repositoryId"
                  data-inspect-button
                  @click="emit('inspectIdentityConfig', repository.repositoryId)"
                >
                  {{ inspectingRepositoryId === repository.repositoryId ? t("policies.inspecting") : t("policies.inspectButton") }}
                </el-button>
              </div>

              <div
                v-if="repository.config"
                class="grid gap-1.5"
              >
                <StatusTag
                  :label="t(repository.inspectStatusKey)"
                  :tone="repository.inspectTone"
                  data-inspect-status
                />
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-inspect-expected
                >
                  {{ t("policies.expectedLabel") }}{{ t("common.labelSeparator") }}{{
                    formatIdentity(repository.config.expected)
                  }}
                </p>
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-inspect-actual
                >
                  {{ t("policies.actualLabel") }}{{ t("common.labelSeparator") }}{{
                    formatIdentity(repository.config.actual)
                  }}
                </p>
                <ul
                  v-if="repository.config.layers.length > 0"
                  class="m-0 list-none p-0"
                  data-inspect-layers
                >
                  <li
                    v-for="layer in repository.config.layers"
                    :key="`${layer.scope}-${layer.key}-${layer.value}`"
                    class="flex flex-wrap gap-1 py-0.5 text-caption text-ink-muted"
                  >
                    <span class="font-medium text-ink">{{ layer.key }}</span>
                    <span>{{ layer.value }}</span>
                    <span class="text-ink-subtle">· {{ t(toGitConfigScopeMessageKey(layer.scope)) }}</span>
                  </li>
                </ul>
                <p
                  v-else
                  class="m-0 text-caption text-ink-subtle"
                >
                  {{ t("policies.noLayers") }}
                </p>
                <p
                  v-if="repository.config.envOverride"
                  class="m-0 text-caption leading-relaxed text-ink-muted"
                  data-inspect-env
                >
                  {{ t("policies.envOverrideHint") }}
                </p>
                <p
                  v-if="repository.config.mismatch"
                  class="m-0 text-caption leading-relaxed text-ink-muted"
                  data-inspect-mismatch
                >
                  {{ t("policies.mismatchHint") }}
                </p>
                <p
                  v-if="repository.config.status === 'indeterminate'"
                  class="m-0 text-caption leading-relaxed text-ink-muted"
                  data-inspect-unresolved
                >
                  {{ t("policies.readFailureHint") }}
                </p>
              </div>
              <p class="m-0 text-caption leading-relaxed text-ink-subtle">
                {{ t("policies.inspectBoundaryHint") }}
              </p>
            </div>

            <div
              class="grid gap-2 rounded-lg border border-line bg-canvas/40 p-3"
              data-identity-apply
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <p class="m-0 text-meta font-medium text-ink">
                  {{ t("policies.applyTitle") }}
                </p>
                <el-button
                  size="small"
                  :disabled="applyDisabled(repository.repositoryId, repository.identityStatus)"
                  :loading="previewingRepositoryId === repository.repositoryId"
                  data-apply-preview
                  @click="emit('previewIdentityApply', repository.repositoryId)"
                >
                  {{ previewingRepositoryId === repository.repositoryId ? t("policies.previewing") : t("policies.applyButton") }}
                </el-button>
              </div>
              <p class="m-0 text-caption leading-relaxed text-ink-muted">
                {{ t("policies.applyHint") }}
              </p>

              <div
                v-if="identityApplyPreviews[repository.repositoryId]"
                class="grid gap-1.5"
                data-apply-preview-panel
              >
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-apply-target
                >
                  {{ t("policies.applyTarget") }}
                </p>
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-apply-expected
                >
                  {{ t("policies.applyExpected") }}{{ t("common.labelSeparator") }}{{
                    identityApplyPreviews[repository.repositoryId].expectedName
                  }} &lt;{{ identityApplyPreviews[repository.repositoryId].expectedEmail }}&gt;
                </p>
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-apply-before
                >
                  {{ t("policies.applyBefore") }}{{ t("common.labelSeparator") }}{{
                    formatLocalIdentity(identityApplyPreviews[repository.repositoryId])
                  }}
                </p>
                <p
                  class="m-0 text-caption text-ink-muted"
                  data-apply-current
                >
                  {{ t("policies.applyCurrent") }}{{ t("common.labelSeparator") }}{{
                    formatIdentity({
                      name: identityApplyPreviews[repository.repositoryId].currentName,
                      email: identityApplyPreviews[repository.repositoryId].currentEmail,
                    })
                  }}
                </p>
                <p
                  v-if="identityApplyPreviews[repository.repositoryId].envOverride"
                  class="m-0 text-caption leading-relaxed text-ink-muted"
                  data-apply-env
                >
                  {{ t("policies.applyEnvWarning") }}
                </p>
                <div class="flex flex-wrap gap-2">
                  <el-button
                    type="primary"
                    size="small"
                    :disabled="busy || applyingRepositoryId !== null"
                    :loading="applyingRepositoryId === repository.repositoryId"
                    data-apply-confirm
                    @click="emit('applyIdentityConfig', repository.repositoryId)"
                  >
                    {{ t("policies.applyConfirm") }}
                  </el-button>
                  <el-button
                    size="small"
                    :disabled="applyingRepositoryId !== null"
                    data-apply-cancel
                    @click="emit('cancelIdentityApply', repository.repositoryId)"
                  >
                    {{ t("policies.applyCancel") }}
                  </el-button>
                </div>
                <p
                  v-if="identityApplyPreviews[repository.repositoryId].status === 'aligned'"
                  class="m-0 text-caption text-success-600"
                  data-apply-done
                >
                  {{ t("policies.applyDone") }}
                </p>
              </div>
            </div>

            <div class="grid gap-1.5">
              <p class="m-0 text-meta font-medium text-ink">
                {{ t("policies.branchRulesTitle") }}
              </p>
              <BranchRulesEditor
                :key="rulesKey(repository.repositoryId, repository.branchRules)"
                :rules="repository.branchRules"
                :busy="busy"
                @save="requestSaveRules(repository.repositoryId, $event)"
              />
            </div>

            <div class="grid gap-1.5">
              <div class="flex items-center justify-between gap-2">
                <p class="m-0 text-meta font-medium text-ink">
                  {{ t("policies.remoteSnapshotTitle") }}
                </p>
                <el-button
                  size="small"
                  :disabled="busy"
                  :loading="busy"
                  data-sync-remotes
                  @click="emit('syncRemotes', repository.repositoryId)"
                >
                  {{ busy ? t("policies.syncingRemotes") : t("policies.syncRemotes") }}
                </el-button>
              </div>
              <ul
                v-if="repository.remotes.length > 0"
                class="m-0 list-none p-0"
              >
                <li
                  v-for="remote in repository.remotes"
                  :key="remote.name"
                  class="flex flex-wrap items-center gap-2 py-0.5 text-caption text-ink-muted"
                  data-remote-row
                >
                  <span class="font-medium text-ink">{{ remote.name }}</span>
                  <span class="text-ink-subtle">{{ t("policies.pushUrlLabel") }}</span>
                  <PathText :path="remote.url" />
                  <span
                    class="text-ink-subtle"
                    data-remote-fetch-url
                  >
                    {{
                      remote.fetchUrl
                        ? `${t("policies.fetchUrlLabel")} ${remote.fetchUrl}`
                        : t("policies.fetchUrlSameAsPush")
                    }}
                  </span>
                </li>
              </ul>
              <p
                v-else
                class="m-0 text-caption leading-relaxed text-ink-muted"
              >
                {{ t("policies.noRemotes") }}
              </p>
              <p
                v-if="repository.remotes.length > 0"
                class="m-0 text-caption leading-relaxed text-ink-subtle"
              >
                {{ t("policies.remoteUrlChanged") }}
              </p>
            </div>
          </div>
        </div>
        <p
          v-else
          class="m-0 text-meta text-ink-muted"
        >
          {{ t("policies.repoRulesEmpty") }}
        </p>
      </SurfaceCard>

      <SurfaceCard :title="t('policies.channelTitle')">
        <p class="m-0 text-meta leading-relaxed text-ink-muted">
          {{ t("policies.channelBody") }}
        </p>
        <p class="m-0 text-meta leading-relaxed text-ink-muted">
          {{ t("policies.timeoutHint") }}
        </p>
        <template #actions>
          <el-button
            size="small"
            @click="emit('navigate', 'settings')"
          >
            {{ t("policies.openSettings") }}
          </el-button>
        </template>
      </SurfaceCard>
    </CardGrid>
  </section>
</template>
