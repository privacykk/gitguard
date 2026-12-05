<script setup lang="ts">
/**
 * 总览：5 秒内回答「保护是否生效、有没有待处理的问题」。
 *
 * 所有数字都来自后端配置，界面不做任何推断：Hook 状态不等于 Healthy 就计入
 * 「需要处理」，无法判断（Unknown）也按需要处理展示。
 * 顶部 Hero 区把保护状态与关键指标合为一体，减少视觉层级。
 * 推送活动热力图自行读取审计数据，不依赖 App.vue 传 props。
 * 展示区块拆到 `components/dashboard/`，这里只装配数据并转发事件。
 */
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import {
  getAuditLog,
  type AuditEvent,
  type PushConfirmation,
  type Settings,
} from "../api";
import DashboardActivity from "../components/dashboard/DashboardActivity.vue";
import DashboardHealth from "../components/dashboard/DashboardHealth.vue";
import DashboardHero from "../components/dashboard/DashboardHero.vue";
import DashboardRepos from "../components/dashboard/DashboardRepos.vue";
import type { DashboardStatusTone } from "../components/dashboard/types";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import StatusTag from "../components/ui/StatusTag.vue";
import type { AppView } from "../navigation";
import type { StatusTone } from "../statusCodes";

const props = defineProps<{
  settings: Settings | null;
  pending: PushConfirmation | null;
  desktopAvailable: boolean;
}>();

/** 需要重新安装 Hook 的仓库：`enabled` 只是占位，后端会保留原有开关。 */
interface ReinstallTarget {
  path: string;
  enabled: boolean;
}

const emit = defineEmits<{
  navigate: [view: AppView];
  reinstall: [targets: ReinstallTarget[]];
}>();

const { t } = useI18n();

/** `settings === null` 表示后端设置根本没取到：此时一切数字与状态都是「未知」。 */
const settingsReady = computed(() => props.settings !== null);
const repositories = computed(() => props.settings?.repositories ?? []);
const protectedCount = computed(
  () =>
    repositories.value.filter((repository) => repository.pushConfirmationEnabled)
      .length,
);
const unregisteredProtected = computed(
  () =>
    props.settings?.global.requireConfirmationForUnregisteredRepositories ??
    false,
);
const emergencyDisabled = computed(
  () => props.settings?.global.emergencyPushDisabled ?? false,
);
// 未知 Hook 状态也算「需要处理」：不能把无法判断的情况显示成正常。
const hookIssues = computed(() =>
  repositories.value.filter((repository) => repository.hookStatus !== "Healthy"),
);
const previewRepositories = computed(() => repositories.value.slice(0, 3));
const pendingCount = computed(() => (props.pending === null ? 0 : 1));
/** 配置层或 IPC 读失败：健康卡会显示异常，Hero 副标题要说清原因。 */
const hasConfigIssue = computed(
  () =>
    props.settings?.configError != null || props.settings?.ipcError != null,
);

/** 推送活动审计数据：首页自行读取，不依赖 App.vue 传 props。 */
const auditEvents = ref<AuditEvent[]>([]);

async function loadAuditEvents(): Promise<void> {
  if (!props.desktopAvailable) {
    return;
  }
  try {
    const log = await getAuditLog();
    auditEvents.value = log.events;
  } catch {
    // 读取失败不改变界面状态：热力图只读，失败时留空。
  }
}

onMounted(() => {
  void loadAuditEvents();
});

/** 至少有一个仓库或未登记仓库受保护，才谈得上「保护运行中」。 */
const protectionActive = computed(
  () =>
    unregisteredProtected.value ||
    repositories.value.some((repository) => repository.pushConfirmationEnabled),
);

const statusTone = computed<DashboardStatusTone>(() => {
  if (!props.desktopAvailable) {
    return "readonly";
  }
  // 紧急禁用优先于一切：开启时所有 push 都被拒绝，绝不能显示成「运行中」。
  if (emergencyDisabled.value) {
    return "blocked";
  }
  // 设置读不到或任一健康项失败都算「需要处理」，不能显示成正常。
  if (!settingsReady.value || hasConfigIssue.value || hookIssues.value.length > 0) {
    return "attention";
  }
  return protectionActive.value ? "running" : "idle";
});

const STATUS_TEXT_KEYS = {
  readonly: "dashboard.statusReadOnly",
  blocked: "dashboard.statusEmergency",
  attention: "dashboard.statusAttention",
  running: "dashboard.statusRunning",
  idle: "dashboard.statusIdle",
} as const;

const STATUS_TAG_TONES: Record<DashboardStatusTone, StatusTone> = {
  readonly: "info",
  blocked: "danger",
  attention: "warning",
  running: "success",
  idle: "info",
};

const statusText = computed(() => t(STATUS_TEXT_KEYS[statusTone.value]));
const statusTagTone = computed(() => STATUS_TAG_TONES[statusTone.value]);

/**
 * Hero 区副标题：当处于 attention 状态时点出具体原因，避免与运行状态卡重复。
 *
 * 运行状态卡逐项列出健康度，这里只做一句总结；没有问题时说「没有待确认请求」。
 */
const heroSubtitle = computed(() => {
  if (statusTone.value !== "attention") {
    return pendingCount.value > 0
      ? t("dashboard.pendingOne")
      : t("dashboard.pendingNone");
  }
  if (hasConfigIssue.value) {
    return t("dashboard.attentionHintConfig");
  }
  if (hookIssues.value.length > 0) {
    return t("dashboard.attentionHintHook", {
      count: hookIssues.value.length,
    });
  }
  return t("dashboard.attentionHintGeneric");
});

function go(view: AppView): void {
  emit("navigate", view);
}

/**
 * 把所有 Hook 有问题的仓库**一次**交给上层处理。
 *
 * 每个仓库各发一个事件会让上层对 N 个仓库做 N 次「安装 + 全量重载设置」；
 * 这里收敛成一批，重载次数与 busy 竞争都只发生一次。
 *
 * 后端 `add_repository` 对已登记路径只刷新 Hook 脚本，保留原有 id 与开关，
 * 因此这里传 `enabled` 只是占位，实际开关不会被改变。
 */
function reinstallHookIssues(): void {
  const targets = hookIssues.value.map((repo) => ({
    path: repo.canonicalPath,
    enabled: repo.pushConfirmationEnabled,
  }));
  if (targets.length > 0) {
    emit("reinstall", targets);
  }
}
</script>

<template>
  <section aria-labelledby="dashboard-title">
    <PageHeader
      title-id="dashboard-title"
      :title="t('dashboard.title')"
      :subtitle="t('dashboard.subtitle')"
    >
      <template #actions>
        <StatusTag
          :label="statusText"
          :tone="statusTagTone"
        />
      </template>
    </PageHeader>

    <DashboardHero
      :tone="statusTone"
      :subtitle="heroSubtitle"
      :settings-ready="settingsReady"
      :repository-count="repositories.length"
      :protected-count="protectedCount"
      :pending-count="pendingCount"
      :unregistered-protected="unregisteredProtected"
      @review="go('approval')"
    />

    <NoticeBanner
      v-if="!desktopAvailable"
      type="info"
      :description="t('dashboard.readOnlyHint')"
      class="mb-4"
    />

    <NoticeBanner
      v-else-if="emergencyDisabled"
      type="error"
      :title="t('dashboard.statusEmergency')"
      :description="t('dashboard.emergencyHint')"
      class="mb-4"
      data-emergency-banner
    >
      <template #action>
        <el-button
          size="small"
          @click="go('policies')"
        >
          {{ t("dashboard.reviewPolicies") }}
        </el-button>
      </template>
    </NoticeBanner>

    <DashboardActivity
      :events="auditEvents"
      @open-audit="go('audit')"
    />

    <!-- 简化为两列：运行状态 + 仓库预览 -->
    <div class="grid items-start gap-3 lg:grid-cols-2">
      <DashboardHealth
        :settings="settings"
        :hook-issue-count="hookIssues.length"
        @reinstall="reinstallHookIssues"
      />

      <DashboardRepos
        :repositories="previewRepositories"
        :settings-ready="settingsReady"
        @manage="go('repositories')"
      />
    </div>
  </section>
</template>