<script setup lang="ts">
/**
 * 策略页的「禁止身份」卡片：逐个身份登记是否禁止推送。
 *
 * 禁止清单只是提交请求；判定仍由 Rust 策略层做出，这里不缓存任何结论。
 */
import { useI18n } from "vue-i18n";
import type { Identity } from "../../api";
import type { AppView } from "../../navigation";
import SettingRow from "../ui/SettingRow.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

defineProps<{
  /** 已登记的提交身份；列表为空时展示空态文案。 */
  identities: Identity[];
  busy: boolean;
}>();

const emit = defineEmits<{
  deny: [identityId: string, denied: boolean];
  navigate: [view: AppView];
}>();

const { t } = useI18n();

/** el-switch 的取值类型包含 active-value/inactive-value；这里只接受布尔开关。 */
function requestDenied(
  identityId: string,
  denied: string | number | boolean,
): void {
  if (typeof denied !== "boolean") {
    return;
  }
  emit("deny", identityId, denied);
}
</script>

<template>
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
</template>