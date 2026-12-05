<script setup lang="ts">
/**
 * 总览 Hero 卡：保护状态与四个关键指标合成一个视觉块。
 *
 * 只负责展示：状态取值、副标题与数字都由视图装配后传入，这里只决定
 * 颜色、图标与文案，不做任何推断或判断。
 */
import {
  CircleCheck,
  FolderOpened,
  Lock,
  Ticket,
  Warning,
} from "@element-plus/icons-vue";
import { computed, type Component } from "vue";
import { useI18n } from "vue-i18n";
import type { DashboardStatusTone } from "./types";

const props = defineProps<{
  tone: DashboardStatusTone;
  subtitle: string;
  settingsReady: boolean;
  repositoryCount: number;
  protectedCount: number;
  pendingCount: number;
  unregisteredProtected: boolean;
}>();

const emit = defineEmits<{ review: [] }>();

const { t } = useI18n();

/** Hero 卡片的色调与图标。 */
const HERO_STYLES: Record<
  DashboardStatusTone,
  { bg: string; border: string; iconBg: string; iconColor: string }
> = {
  running: {
    bg: "bg-success-50",
    border: "border-success-100",
    iconBg: "bg-success-600",
    iconColor: "text-white",
  },
  attention: {
    bg: "bg-warning-50",
    border: "border-warning-100",
    iconBg: "bg-warning-600",
    iconColor: "text-white",
  },
  blocked: {
    bg: "bg-danger-50",
    border: "border-danger-100",
    iconBg: "bg-danger-600",
    iconColor: "text-white",
  },
  readonly: {
    bg: "bg-info-50",
    border: "border-line",
    iconBg: "bg-ink-muted",
    iconColor: "text-white",
  },
  idle: {
    bg: "bg-info-50",
    border: "border-line",
    iconBg: "bg-brand-600",
    iconColor: "text-white",
  },
};

const heroStyle = computed(() => HERO_STYLES[props.tone]);

const heroIcon = computed<Component>(() => {
  switch (props.tone) {
    case "running":
      return CircleCheck;
    case "attention":
      return Warning;
    case "blocked":
      return Warning;
    case "readonly":
      return Lock;
    default:
      return Lock;
  }
});

/** Hero 区四个指标：内联在状态卡里，减少视觉层级。 */
interface QuickStat {
  label: string;
  value: string | number;
  icon: Component;
  tone: "default" | "brand" | "success" | "warning";
}

const quickStats = computed<QuickStat[]>(() => [
  {
    label: t("dashboard.stats.repositories"),
    value: props.settingsReady ? props.repositoryCount : "—",
    icon: FolderOpened,
    tone: "brand",
  },
  {
    label: t("dashboard.stats.protectedRepositories"),
    value: props.settingsReady ? props.protectedCount : "—",
    icon: Lock,
    tone: "success",
  },
  {
    label: t("dashboard.stats.pending"),
    value: props.pendingCount,
    icon: Ticket,
    tone: props.pendingCount > 0 ? "warning" : "default",
  },
  {
    label: t("dashboard.stats.unregistered"),
    value: props.settingsReady
      ? props.unregisteredProtected
        ? t("common.enabled")
        : t("common.disabled")
      : "—",
    icon: Warning,
    tone: props.unregisteredProtected ? "success" : "default",
  },
]);

const QUICK_STAT_TONE_TEXT: Record<string, string> = {
  default: "text-ink",
  brand: "text-brand-600",
  success: "text-success-600",
  warning: "text-warning-600",
};

const QUICK_STAT_TONE_ICON: Record<string, string> = {
  default: "text-ink-subtle",
  brand: "text-brand-600",
  success: "text-success-600",
  warning: "text-warning-600",
};

/** 有待确认请求时跳转到审批页；跳转由视图负责。 */
function requestReview(): void {
  emit("review");
}
</script>

<template>
  <!-- Hero 状态区：保护状态 + 关键指标合为一体，减少视觉层级 -->
  <div
    :class="[
      'mb-4 overflow-hidden rounded-hero border shadow-hero',
      heroStyle.bg,
      heroStyle.border,
    ]"
  >
    <!-- 状态行 -->
    <div class="flex items-center gap-4 p-5">
      <div
        :class="[
          'grid size-12 shrink-0 place-items-center rounded-card shadow-sm',
          heroStyle.iconBg,
          heroStyle.iconColor,
        ]"
        aria-hidden="true"
      >
        <el-icon :size="24">
          <component :is="heroIcon" />
        </el-icon>
      </div>
      <div class="min-w-0 flex-1">
        <p class="m-0 text-title font-semibold text-ink">
          {{ subtitle }}
        </p>
      </div>
      <el-button
        v-if="pendingCount > 0"
        type="primary"
        size="small"
        @click="requestReview"
      >
        {{ t("dashboard.reviewApproval") }}
      </el-button>
    </div>

    <!-- 指标行：内嵌在 Hero 卡底部，与状态共享一个视觉块 -->
    <div class="grid grid-cols-4 border-t border-line/40 bg-surface/60">
      <div
        v-for="stat in quickStats"
        :key="stat.label"
        data-stat
        class="flex min-w-0 items-center gap-2.5 px-4 py-3 [&:not(:last-child)]:border-r [&:not(:last-child)]:border-line/40"
      >
        <el-icon
          :class="QUICK_STAT_TONE_ICON[stat.tone]"
          class="shrink-0 text-title"
          aria-hidden="true"
        >
          <component :is="stat.icon" />
        </el-icon>
        <div class="min-w-0">
          <p class="m-0 text-caption leading-tight text-ink-subtle">
            {{ stat.label }}
          </p>
          <p
            :class="[
              'm-0 mt-0.5 text-metric leading-none font-semibold tabular-nums',
              QUICK_STAT_TONE_TEXT[stat.tone],
            ]"
          >
            {{ stat.value }}
          </p>
        </div>
      </div>
    </div>
  </div>
</template>