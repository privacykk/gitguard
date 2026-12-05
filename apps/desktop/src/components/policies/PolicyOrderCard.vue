<script setup lang="ts">
/**
 * 策略页的「判定优先级」卡片：只说明 Rust 侧固定优先级链的顺序。
 *
 * 内容全部来自 i18n，不含控件，也不参与任何判定。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import StepList from "../ui/StepList.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

const { t } = useI18n();

const orderSteps = computed(() => [
  t("policies.orderStep1"),
  t("policies.orderStep2"),
  t("policies.orderStep3"),
  t("policies.orderStep4"),
  t("policies.orderStep5"),
  t("policies.orderStep6"),
]);
</script>

<template>
  <SurfaceCard :title="t('policies.orderTitle')">
    <StepList :steps="orderSteps" />
  </SurfaceCard>
</template>