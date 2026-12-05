<script setup lang="ts">
/**
 * 总览的运行状态卡：配置文件、IPC 与 Hook 安装状态三行，
 * 外加「一次重装全部问题 Hook」的快捷入口。
 *
 * 只展示传入的设置与计数：健康项的文案与色调在这里按同一规则装配，
 * 重装由视图转发给上层，因为每多一次上层重载就多一次 busy 竞争。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Settings } from "../../api";
import StatusTag from "../ui/StatusTag.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";
import type { DashboardHealthItem, DashboardHookSummary } from "./types";

const props = defineProps<{
  settings: Settings | null;
  hookIssueCount: number;
}>();

const emit = defineEmits<{ reinstall: [] }>();

const { t } = useI18n();

/** 健康项：取不到设置时显示「状态未知」，而不是「正常」。 */
function healthItem(
  error: string | null | undefined,
  healthyText: string,
  errorText: string,
  unknownText: string,
): DashboardHealthItem {
  if (props.settings === null) {
    return { text: unknownText, badge: t("common.unknown"), tone: "warning" };
  }
  return error === null || error === undefined
    ? { text: healthyText, badge: t("common.ok"), tone: "success" }
    : { text: errorText, badge: t("common.error"), tone: "danger" };
}

const configHealth = computed(() =>
  healthItem(
    props.settings?.configError,
    t("dashboard.configHealthy"),
    t("dashboard.configError"),
    t("dashboard.configUnknown"),
  ),
);

const ipcHealth = computed(() =>
  healthItem(
    props.settings?.ipcError,
    t("dashboard.ipcHealthy"),
    t("dashboard.ipcError"),
    t("dashboard.ipcUnknown"),
  ),
);

const hookSummary = computed<DashboardHookSummary>(() => {
  const settings = props.settings;
  if (settings === null) {
    return { text: t("dashboard.hooksUnknown"), tone: "warning" };
  }
  if (settings.repositories.length === 0) {
    return { text: t("dashboard.hooksEmpty"), tone: "info" };
  }
  if (props.hookIssueCount === 0) {
    return { text: t("dashboard.hooksHealthy"), tone: "success" };
  }
  return {
    text: t("dashboard.hooksIssues", { count: props.hookIssueCount }),
    tone: "warning",
  };
});

function requestReinstall(): void {
  emit("reinstall");
}
</script>

<template>
  <SurfaceCard :title="t('dashboard.healthTitle')">
    <ul class="m-0 grid list-none gap-2.5 p-0">
      <li class="flex items-center justify-between gap-2">
        <span class="text-meta text-ink">{{ configHealth.text }}</span>
        <StatusTag
          :label="configHealth.badge"
          :tone="configHealth.tone"
          :dot="false"
        />
      </li>
      <li class="flex items-center justify-between gap-2">
        <span class="text-meta text-ink">{{ ipcHealth.text }}</span>
        <StatusTag
          :label="ipcHealth.badge"
          :tone="ipcHealth.tone"
          :dot="false"
        />
      </li>
    </ul>

    <div class="mt-3 border-t border-line-soft pt-3">
      <h3 class="m-0 mb-1 text-meta font-semibold text-ink">
        {{ t("dashboard.hooksTitle") }}
      </h3>
      <p class="m-0 mb-2 text-caption leading-relaxed text-ink-muted">
        {{ t("dashboard.hooksHint") }}
      </p>
      <div class="flex flex-wrap items-center gap-2">
        <StatusTag
          :label="hookSummary.text"
          :tone="hookSummary.tone"
          :dot="false"
        />
        <el-button
          v-if="hookIssueCount > 0"
          size="small"
          plain
          data-reinstall-hooks
          @click="requestReinstall"
        >
          {{ t("dashboard.hooksAction") }}
        </el-button>
      </div>
      <p
        v-if="hookIssueCount > 0"
        class="m-0 mt-1.5 text-caption leading-relaxed text-ink-muted"
      >
        {{ t("dashboard.hooksActionHint") }}
      </p>
    </div>
  </SurfaceCard>
</template>