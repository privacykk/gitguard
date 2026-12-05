<script setup lang="ts">
/**
 * 总览：5 秒内回答「保护是否生效、有没有待处理的问题」。
 *
 * 所有数字都来自后端配置，界面不做任何推断：Hook 状态不等于 Healthy 就计入
 * 「需要处理」，无法判断（Unknown）也按需要处理展示。
 * 顶部 Hero 区把保护状态与关键指标合为一体，减少视觉层级。
 * 推送活动热力图自行读取审计数据，不依赖 App.vue 传 props。
 */
import {
  CircleCheck,
  FolderOpened,
  Lock,
  Ticket,
  Warning,
} from "@element-plus/icons-vue";
import { computed, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { getAuditLog, type AuditEvent, type PushConfirmation, type Settings } from "../api";
import EmptyPanel from "../components/ui/EmptyPanel.vue";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import PushActivityGraph from "../components/ui/PushActivityGraph.vue";
import RepoRow from "../components/ui/RepoRow.vue";
import StatusTag from "../components/ui/StatusTag.vue";
import SurfaceCard from "../components/ui/SurfaceCard.vue";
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

/** 健康项：取不到设置时显示「状态未知」，而不是「正常」。 */
interface HealthItem {
  text: string;
  badge: string;
  tone: StatusTone;
}

function healthItem(
  error: string | null | undefined,
  healthyText: string,
  errorText: string,
  unknownText: string,
): HealthItem {
  if (!settingsReady.value) {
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
const hasAttention = computed(
  () =>
    !settingsReady.value ||
    configHealth.value.tone === "danger" ||
    ipcHealth.value.tone === "danger" ||
    hookIssues.value.length > 0,
);
/** 至少有一个仓库或未登记仓库受保护，才谈得上「保护运行中」。 */
const protectionActive = computed(
  () =>
    unregisteredProtected.value ||
    repositories.value.some((repository) => repository.pushConfirmationEnabled),
);

const statusTone = computed<
  "readonly" | "blocked" | "attention" | "running" | "idle"
>(() => {
  if (!props.desktopAvailable) {
    return "readonly";
  }
  // 紧急禁用优先于一切：开启时所有 push 都被拒绝，绝不能显示成「运行中」。
  if (emergencyDisabled.value) {
    return "blocked";
  }
  if (hasAttention.value) {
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

const STATUS_TAG_TONES: Record<
  "readonly" | "blocked" | "attention" | "running" | "idle",
  StatusTone
> = {
  readonly: "info",
  blocked: "danger",
  attention: "warning",
  running: "success",
  idle: "info",
};

/** Hero 卡片的色调与图标。 */
const HERO_STYLES: Record<
  typeof statusTone.value,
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

const heroIcon = computed(() => {
  switch (statusTone.value) {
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

const statusText = computed(() => t(STATUS_TEXT_KEYS[statusTone.value]));
const statusTagTone = computed(() => STATUS_TAG_TONES[statusTone.value]);
const heroStyle = computed(() => HERO_STYLES[statusTone.value]);

/** Hero 区四个指标：内联在状态卡里，减少视觉层级。 */
interface QuickStat {
  label: string;
  value: string | number;
  icon: typeof FolderOpened;
  tone: "default" | "brand" | "success" | "warning";
}

const quickStats = computed<QuickStat[]>(() => [
  {
    label: t("dashboard.stats.repositories"),
    value: settingsReady.value ? repositories.value.length : "—",
    icon: FolderOpened,
    tone: "brand",
  },
  {
    label: t("dashboard.stats.protectedRepositories"),
    value: settingsReady.value ? protectedCount.value : "—",
    icon: Lock,
    tone: "success",
  },
  {
    label: t("dashboard.stats.pending"),
    value: pendingCount.value,
    icon: Ticket,
    tone: pendingCount.value > 0 ? "warning" : "default",
  },
  {
    label: t("dashboard.stats.unregistered"),
    value: settingsReady.value
      ? unregisteredProtected.value
        ? t("common.enabled")
        : t("common.disabled")
      : "—",
    icon: Warning,
    tone: unregisteredProtected.value ? "success" : "default",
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

const hookSummary = computed(() => {
  if (!settingsReady.value) {
    return { text: t("dashboard.hooksUnknown"), tone: "warning" as StatusTone };
  }
  if (repositories.value.length === 0) {
    return { text: t("dashboard.hooksEmpty"), tone: "info" as StatusTone };
  }
  if (hookIssues.value.length === 0) {
    return { text: t("dashboard.hooksHealthy"), tone: "success" as StatusTone };
  }
  return {
    text: t("dashboard.hooksIssues", { count: hookIssues.value.length }),
    tone: "warning" as StatusTone,
  };
});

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
  if (configHealth.value.tone === "danger" || ipcHealth.value.tone === "danger") {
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
            {{ heroSubtitle }}
          </p>
        </div>
        <el-button
          v-if="pendingCount > 0"
          type="primary"
          size="small"
          @click="go('approval')"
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

    <!-- 推送活动热力图 -->
    <SurfaceCard
      :title="t('dashboard.activityTitle')"
      :description="t('dashboard.activityHint')"
      class="mb-3"
    >
      <PushActivityGraph :events="auditEvents" />
      <template #actions>
        <el-button
          size="small"
          @click="go('audit')"
        >
          {{ t("dashboard.viewAudit") }}
        </el-button>
      </template>
    </SurfaceCard>

    <!-- 简化为两列：运行状态 + 仓库预览 -->
    <div class="grid items-start gap-3 lg:grid-cols-2">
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
              v-if="hookIssues.length > 0"
              size="small"
              plain
              data-reinstall-hooks
              @click="reinstallHookIssues"
            >
              {{ t("dashboard.hooksAction") }}
            </el-button>
          </div>
          <p
            v-if="hookIssues.length > 0"
            class="m-0 mt-1.5 text-caption leading-relaxed text-ink-muted"
          >
            {{ t("dashboard.hooksActionHint") }}
          </p>
        </div>
      </SurfaceCard>

      <SurfaceCard :title="t('dashboard.repositoriesTitle')">
        <ul
          v-if="previewRepositories.length > 0"
          class="m-0 list-none p-0"
        >
          <RepoRow
            v-for="repository in previewRepositories"
            :key="repository.repositoryId"
            :repository="repository"
          />
        </ul>
        <EmptyPanel
          v-else-if="!settingsReady"
          :title="t('common.loadFailed')"
        />
        <EmptyPanel
          v-else
          :title="t('dashboard.hooksEmpty')"
        />
        <template #actions>
          <el-button
            size="small"
            @click="go('repositories')"
          >
            {{ t("common.manage") }}
          </el-button>
        </template>
      </SurfaceCard>
    </div>
  </section>
</template>
