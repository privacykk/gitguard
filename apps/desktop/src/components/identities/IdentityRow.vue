<script setup lang="ts">
/**
 * 身份列表的一行：展示名、状态、引用面与四个动作，外加「禁止推送」开关。
 *
 * 按钮只发出请求：真实禁止状态与生效范围始终来自 Rust 返回的配置；
 * 未知状态按「已停用」展示，不猜成可用。
 */
import { useI18n } from "vue-i18n";
import type { Identity } from "../../api";
import {
  toIdentityStatusMessageKey,
  toIdentityStatusTone,
  type StatusTone,
} from "../../statusCodes";
import SettingRow from "../ui/SettingRow.vue";
import StatusTag from "../ui/StatusTag.vue";
import { identityTitle } from "./identityTitle";

const props = defineProps<{
  identity: Identity;
  busy: boolean;
}>();

const emit = defineEmits<{
  edit: [identity: Identity];
  toggleDefault: [identity: Identity];
  toggleStatus: [identity: Identity];
  remove: [identity: Identity];
  denied: [identityId: string, denied: boolean];
}>();

const { t } = useI18n();

/** 列表行上的状态文案；未知状态落到「已停用」文案。 */
function statusLabel(identity: Identity): string {
  return t(toIdentityStatusMessageKey(identity.status));
}

function statusTone(identity: Identity): StatusTone {
  return toIdentityStatusTone(identity.status);
}

function requestEdit(): void {
  emit("edit", props.identity);
}

function requestDefault(): void {
  if (props.busy) {
    return;
  }
  emit("toggleDefault", props.identity);
}

function requestStatus(): void {
  if (props.busy) {
    return;
  }
  emit("toggleStatus", props.identity);
}

/** 只发出移除请求：二次确认与真正的删除由视图和后端负责。 */
function requestRemove(): void {
  if (props.busy) {
    return;
  }
  emit("remove", props.identity);
}

/** 开关只发出请求：el-switch 的取值还可能是字符串/数字，这里只接受布尔值。 */
function requestDenied(value: string | number | boolean): void {
  if (typeof value !== "boolean") {
    return;
  }
  emit("denied", props.identity.identityId, value);
}
</script>

<template>
  <li
    class="grid gap-2 rounded-lg border border-line-soft bg-canvas/40 p-3"
    data-identity-row
  >
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <p class="m-0 flex flex-wrap items-center gap-2 text-sm font-medium text-ink">
          {{ identityTitle(identity) }}
          <StatusTag
            :label="statusLabel(identity)"
            :tone="statusTone(identity)"
            data-identity-status
          />
          <StatusTag
            v-if="identity.isDefault"
            :label="t('identities.defaultTag')"
            tone="info"
            data-identity-default-tag
          />
          <el-tag
            :type="identity.denied ? 'danger' : 'success'"
            size="small"
            effect="plain"
            round
            disable-transitions
          >
            {{ identity.denied ? t("identities.deniedTag") : t("identities.allowedTag") }}
          </el-tag>
        </p>
        <p class="mt-1 text-caption text-ink-muted">
          {{ identity.name }} &lt;{{ identity.email }}&gt;
        </p>
        <p
          class="mt-0.5 text-caption text-ink-subtle"
          data-identity-references
        >
          {{
            identity.referencedRepoCount > 0
              ? t("identities.referencedCount", { count: identity.referencedRepoCount })
              : t("identities.unreferenced")
          }}
        </p>
      </div>
      <div class="flex shrink-0 flex-wrap items-center gap-2">
        <el-button
          size="small"
          :disabled="busy"
          data-identity-edit
          @click="requestEdit"
        >
          {{ t("identities.editButton") }}
        </el-button>
        <el-button
          size="small"
          :disabled="busy"
          data-identity-default
          @click="requestDefault"
        >
          {{ identity.isDefault ? t("identities.unsetDefaultButton") : t("identities.setDefaultButton") }}
        </el-button>
        <el-button
          size="small"
          :disabled="busy"
          data-identity-toggle-status
          @click="requestStatus"
        >
          {{ identity.status === "active" ? t("identities.disableButton") : t("identities.enableButton") }}
        </el-button>
        <el-button
          size="small"
          type="danger"
          plain
          :disabled="busy"
          data-identity-remove
          @click="requestRemove"
        >
          {{ t("identities.deleteButton") }}
        </el-button>
      </div>
    </div>
    <SettingRow
      class="border-t border-line-soft pt-2"
      :label="t('identities.denyLabel')"
    >
      <el-switch
        :model-value="identity.denied"
        :disabled="busy"
        :aria-label="t('identities.denyLabel')"
        data-identity-deny
        @update:model-value="requestDenied"
      />
    </SettingRow>
  </li>
</template>