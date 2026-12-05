<script setup lang="ts">
/**
 * 策略页的「确认通道与超时」卡片：只说明当前通道，具体设置在设置页。
 *
 * 超时属于配置项，这里的按钮只做导航，不改任何值。
 */
import { useI18n } from "vue-i18n";
import type { AppView } from "../../navigation";
import SurfaceCard from "../ui/SurfaceCard.vue";

const emit = defineEmits<{
  navigate: [view: AppView];
}>();

const { t } = useI18n();
</script>

<template>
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
</template>