<script setup lang="ts">
/**
 * 删除身份时的「接管绑定」面板：被引用或是默认身份时，必须先选一个接管者。
 *
 * 组件只收集选择：删除请求、编辑态复位与设置重载都由视图发起，
 * 真实的绑定变更在 Rust 侧执行。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Identity } from "../../api";
import { identityTitle } from "./identityTitle";

const props = defineProps<{
  pending: Identity;
  identities: Identity[];
  replacementId: string;
  busy: boolean;
}>();

const emit = defineEmits<{
  updateReplacementId: [value: string];
  confirm: [replacementId: string | null];
  cancel: [];
}>();

const { t } = useI18n();

/** 能接管的身份：已启用、不是待删除的那个。 */
const candidates = computed(() =>
  props.identities.filter(
    (identity) =>
      identity.status === "active" &&
      identity.identityId !== props.pending.identityId,
  ),
);

/** 被引用或本身就是默认身份时，删除必须先拿到一个接管者。 */
const needsReplacement = computed(
  () => props.pending.referencedRepoCount > 0 || props.pending.isDefault,
);

const canConfirm = computed(
  () => !needsReplacement.value || props.replacementId !== "",
);

function updateReplacementId(value: string): void {
  emit("updateReplacementId", value);
}

function confirm(): void {
  if (props.busy || !canConfirm.value) {
    return;
  }
  emit(
    "confirm",
    needsReplacement.value ? props.replacementId : null,
  );
}

function cancel(): void {
  emit("cancel");
}
</script>

<template>
  <div
    class="mt-3 grid gap-2 rounded-lg border border-line bg-canvas/40 p-3"
    data-identity-replace
  >
    <p class="m-0 text-meta font-medium text-ink">
      {{
        needsReplacement
          ? t("identities.replaceTitle")
          : identityTitle(pending)
      }}
    </p>
    <p
      class="m-0 text-caption leading-relaxed text-ink-muted"
      data-identity-replace-hint
    >
      {{
        needsReplacement
          ? t("identities.replaceHint")
          : t("identities.deleteHint")
      }}
    </p>

    <label
      v-if="needsReplacement"
      class="grid gap-1.5"
      for="identity-replacement"
    >
      <span class="text-meta font-medium text-ink">
        {{ t("identities.replaceLabel") }}
      </span>
      <el-select
        id="identity-replacement"
        :model-value="replacementId"
        :placeholder="t('identities.replacePlaceholder')"
        :disabled="busy || candidates.length === 0"
        class="w-full"
        data-identity-replace-select
        @update:model-value="updateReplacementId"
      >
        <el-option
          v-for="candidate in candidates"
          :key="candidate.identityId"
          :label="`${identityTitle(candidate)} <${candidate.email}>`"
          :value="candidate.identityId"
          :data-identity-replace-option="candidate.identityId"
        />
      </el-select>
    </label>
    <p
      v-if="needsReplacement && candidates.length === 0"
      class="m-0 text-caption text-ink-subtle"
      data-identity-replace-empty
    >
      {{ t("identities.replaceNoCandidate") }}
    </p>

    <div class="flex flex-wrap items-center gap-2">
      <el-button
        type="danger"
        size="small"
        :disabled="busy || !canConfirm"
        data-identity-replace-confirm
        @click="confirm"
      >
        {{ t("identities.replaceConfirm") }}
      </el-button>
      <el-button
        size="small"
        :disabled="busy"
        data-identity-replace-cancel
        @click="cancel"
      >
        {{ t("identities.replaceCancel") }}
      </el-button>
    </div>
  </div>
</template>