<script setup lang="ts">
/**
 * 策略页里的单个仓库区块：身份绑定、配置检测、应用配置、分支规则与 remote 快照。
 *
 * 这里每个控件都只提交请求；放行决定始终由 Rust 策略层按固定优先级做出。
 * 「配置生效检测」与应用配置的差异预览都是只读诊断：不写 Git 配置、不做网络探测，
 * 也不参与任何放行判断；只有用户点确认后才由后端写该仓库本地身份配置。
 */
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type {
  BranchRule,
  Identity,
  IdentityApplyPreview,
  IdentityConfig,
  IdentityFields,
  RepositorySettings,
} from "../../api";
import {
  isBindingModeCode,
  toGitConfigScopeMessageKey,
  toIdentityConfigStatusMessageKey,
  toIdentityConfigStatusTone,
  toRepoIdentityStatusMessageKey,
  toRepoIdentityStatusTone,
  type BindingModeCode,
} from "../../statusCodes";
import BranchRulesEditor from "../ui/BranchRulesEditor.vue";
import PathText from "../ui/PathText.vue";
import StatusTag from "../ui/StatusTag.vue";
import PolicyRepoRemotes from "./PolicyRepoRemotes.vue";

const props = defineProps<{
  repository: RepositorySettings;
  /** 已取回的诊断结果；为 null 时不给任何结论。 */
  config: IdentityConfig | null;
  /** 已登记的提交身份；只有启用的身份可以被新绑定选中。 */
  identities: Identity[];
  busy: boolean;
  /** 正在检测的仓库 id；同一时间只允许一个读取，避免堆叠 Git 子进程。 */
  inspectingRepositoryId: string | null;
  /** 「应用配置」的差异预览；只读，确认前不写 Git 配置。 */
  preview: IdentityApplyPreview | null;
  previewingRepositoryId: string | null;
  applyingRepositoryId: string | null;
}>();

/** 事件带上仓库 id，让页面只做转发，不必再包一层闭包。 */
const emit = defineEmits<{
  setBinding: [
    repositoryId: string,
    mode: BindingModeCode,
    identityId: string | null,
  ];
  inspect: [repositoryId: string];
  syncRemotes: [repositoryId: string];
  previewApply: [repositoryId: string];
  applyIdentity: [repositoryId: string];
  cancelApply: [repositoryId: string];
  saveBranchRules: [repositoryId: string, rules: BranchRule[]];
}>();

const { t } = useI18n();

/**
 * 没取到结果时用「无法判断」的稳定码文案，绝不默认成「与 Git 一致」。
 */
const inspectStatusKey = computed(() =>
  toIdentityConfigStatusMessageKey(props.config?.status),
);
const inspectTone = computed(() =>
  toIdentityConfigStatusTone(props.config?.status),
);

/** 只有已启用的身份可以被新绑定选中；停用身份不能静默接管。 */
const bindableIdentities = computed(() =>
  props.identities.filter((identity) => identity.status === "active"),
);

/** 本地记住「刚刚切到显式模式但还没选目标」的草稿，仅供下拉框回显。 */
const bindingDraft = ref<string | null>(null);

/** 分支规则内容签名：变化时让编辑器重新挂载，草稿从最新配置初始化。 */
function rulesKey(rules: BranchRule[]): string {
  const encoded = rules
    .map((rule) => `${rule.pattern}:${rule.decision}`)
    .join("|");
  return `${props.repository.repositoryId}#${encoded}`;
}

/**
 * 切换绑定模式。
 *
 * `inherit` 直接清空绑定回到跟随全局默认；`explicit` 必须带一个目标身份，
 * 没有可用身份时后端会拒，所以下拉框里直接禁掉这个选项（见模板）。
 */
function requestMode(currentIdentityId: string | null, value: unknown): void {
  if (!isBindingModeCode(value)) {
    return;
  }
  if (value === "inherit") {
    bindingDraft.value = "";
    emit("setBinding", props.repository.repositoryId, "inherit", null);
    return;
  }
  const target = currentIdentityId ?? bindableIdentities.value[0]?.identityId;
  if (target === undefined) {
    return;
  }
  bindingDraft.value = target;
  emit("setBinding", props.repository.repositoryId, "explicit", target);
}

/** 显式模式下换一个绑定身份；空值不构成一次写入。 */
function requestTarget(value: unknown): void {
  if (typeof value !== "string" || value === "") {
    return;
  }
  bindingDraft.value = value;
  emit("setBinding", props.repository.repositoryId, "explicit", value);
}

function requestSaveRules(rules: BranchRule[]): void {
  emit("saveBranchRules", props.repository.repositoryId, rules);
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
function applyDisabled(identityStatus: string): boolean {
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
  <div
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
            @update:model-value="requestMode(repository.boundIdentityId, $event)"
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
            :model-value="repository.boundIdentityId ?? bindingDraft ?? ''"
            :placeholder="t('policies.noBoundIdentity')"
            :disabled="busy"
            class="w-full"
            data-bind-target
            @update:model-value="requestTarget"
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
          @click="emit('inspect', repository.repositoryId)"
        >
          {{ inspectingRepositoryId === repository.repositoryId ? t("policies.inspecting") : t("policies.inspectButton") }}
        </el-button>
      </div>

      <div
        v-if="config"
        class="grid gap-1.5"
      >
        <StatusTag
          :label="t(inspectStatusKey)"
          :tone="inspectTone"
          data-inspect-status
        />
        <p
          class="m-0 text-caption text-ink-muted"
          data-inspect-expected
        >
          {{ t("policies.expectedLabel") }}{{ t("common.labelSeparator") }}{{
            formatIdentity(config.expected)
          }}
        </p>
        <p
          class="m-0 text-caption text-ink-muted"
          data-inspect-actual
        >
          {{ t("policies.actualLabel") }}{{ t("common.labelSeparator") }}{{
            formatIdentity(config.actual)
          }}
        </p>
        <ul
          v-if="config.layers.length > 0"
          class="m-0 list-none p-0"
          data-inspect-layers
        >
          <li
            v-for="layer in config.layers"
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
          v-if="config.envOverride"
          class="m-0 text-caption leading-relaxed text-ink-muted"
          data-inspect-env
        >
          {{ t("policies.envOverrideHint") }}
        </p>
        <p
          v-if="config.mismatch"
          class="m-0 text-caption leading-relaxed text-ink-muted"
          data-inspect-mismatch
        >
          {{ t("policies.mismatchHint") }}
        </p>
        <p
          v-if="config.status === 'indeterminate'"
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
          :disabled="applyDisabled(repository.identityStatus)"
          :loading="previewingRepositoryId === repository.repositoryId"
          data-apply-preview
          @click="emit('previewApply', repository.repositoryId)"
        >
          {{ previewingRepositoryId === repository.repositoryId ? t("policies.previewing") : t("policies.applyButton") }}
        </el-button>
      </div>
      <p class="m-0 text-caption leading-relaxed text-ink-muted">
        {{ t("policies.applyHint") }}
      </p>

      <div
        v-if="preview"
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
            preview.expectedName
          }} &lt;{{ preview.expectedEmail }}&gt;
        </p>
        <p
          class="m-0 text-caption text-ink-muted"
          data-apply-before
        >
          {{ t("policies.applyBefore") }}{{ t("common.labelSeparator") }}{{
            formatLocalIdentity(preview)
          }}
        </p>
        <p
          class="m-0 text-caption text-ink-muted"
          data-apply-current
        >
          {{ t("policies.applyCurrent") }}{{ t("common.labelSeparator") }}{{
            formatIdentity({
              name: preview.currentName,
              email: preview.currentEmail,
            })
          }}
        </p>
        <p
          v-if="preview.envOverride"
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
            @click="emit('applyIdentity', repository.repositoryId)"
          >
            {{ t("policies.applyConfirm") }}
          </el-button>
          <el-button
            size="small"
            :disabled="applyingRepositoryId !== null"
            data-apply-cancel
            @click="emit('cancelApply', repository.repositoryId)"
          >
            {{ t("policies.applyCancel") }}
          </el-button>
        </div>
        <p
          v-if="preview.status === 'aligned'"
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
        :key="rulesKey(repository.branchRules)"
        :rules="repository.branchRules"
        :busy="busy"
        @save="requestSaveRules"
      />
    </div>

    <PolicyRepoRemotes
      :remotes="repository.remotes"
      :busy="busy"
      @sync="emit('syncRemotes', repository.repositoryId)"
    />
  </div>
</template>