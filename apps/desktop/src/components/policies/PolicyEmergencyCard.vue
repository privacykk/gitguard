<script setup lang="ts">
/**
 * 策略页的「紧急开关」卡片：打开后所有 push 一律拒绝。
 *
 * 这只是提交请求；真正的判定由 Rust 策略层按优先级链做出，
 * 界面状态不构成安全控制。
 */
import { useI18n } from "vue-i18n";
import SettingRow from "../ui/SettingRow.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

defineProps<{
  /** 已取回设置里紧急开关的值；`ready` 为 false 时这份值不可信。 */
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
function requestEmergency(enabled: string | number | boolean): void {
  if (typeof enabled !== "boolean") {
    return;
  }
  emit("set", enabled);
}
</script>

<template>
  <SurfaceCard :title="t('policies.emergencyTitle')">
    <SettingRow
      :label="t('policies.emergencyLabel')"
      :hint="t('policies.emergencyHint')"
    >
      <el-switch
        :model-value="enabled"
        :disabled="busy || !ready"
        :aria-label="t('policies.emergencyLabel')"
        data-emergency-switch
        @update:model-value="requestEmergency"
      />
    </SettingRow>
  </SurfaceCard>
</template>