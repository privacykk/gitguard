<script setup lang="ts">
/**
 * 策略页的「全局默认」卡片：未登记仓库是否也要二次确认。
 *
 * 开关只发出请求，真实状态来自 Rust 返回的配置；设置没取到时显示「未知」，
 * 不把缺失状态显示成「关闭」再让人点。
 */
import { useI18n } from "vue-i18n";
import SettingRow from "../ui/SettingRow.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

defineProps<{
  /** 已取回设置里该开关的值；`ready` 为 false 时这份值不可信。 */
  enabled: boolean;
  busy: boolean;
  /** 设置是否已取回；未知状态不渲染成「关闭」。 */
  ready: boolean;
}>();

const emit = defineEmits<{
  set: [enabled: boolean];
}>();

const { t } = useI18n();

/** el-switch 的取值类型包含 active-value/inactive-value；这里只接受布尔开关。 */
function requestUnregisteredProtection(enabled: string | number | boolean): void {
  if (typeof enabled !== "boolean") {
    return;
  }
  emit("set", enabled);
}
</script>

<template>
  <SurfaceCard
    :title="t('policies.globalTitle')"
    :description="t('policies.globalHint')"
  >
    <SettingRow :label="t('policies.unregisteredProtection')">
      <div class="flex items-center gap-2">
        <span
          v-if="!ready"
          class="text-caption text-ink-subtle"
        >
          {{ t("common.unknown") }}
        </span>
        <el-switch
          :model-value="enabled"
          :disabled="busy || !ready"
          :aria-label="t('policies.unregisteredProtection')"
          data-unregistered-switch
          @update:model-value="requestUnregisteredProtection"
        />
      </div>
    </SettingRow>
  </SurfaceCard>
</template>