<script setup lang="ts">
/**
 * 推送活动热力图：类似 GitHub contribution graph，按天聚合推送确认事件。
 *
 * 纯展示组件：数据由父组件传入，不做任何策略判断。
 * 绿色块表示已放行、红色块表示已拒绝、灰色块表示有请求但结果未知。
 * 色块深浅按当天事件数量分档，让用户一眼看到推送频率与拒绝趋势。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AuditEvent } from "../../api";

const props = withDefaults(
  defineProps<{
    events: AuditEvent[];
    /** 展示最近多少周；默认 26 周（约半年），与 GitHub 一致。 */
    weeks?: number;
  }>(),
  { weeks: 26 },
);

const { t } = useI18n();

/** 一天的聚合结果。 */
interface DayBucket {
  /** 日期 key：YYYY-MM-DD（UTC）。 */
  dateKey: string;
  /** 用于 tooltip 的本地化日期。 */
  dateLabel: string;
  /** 当天总事件数。 */
  total: number;
  /** 放行数。 */
  allowed: number;
  /** 拒绝数。 */
  rejected: number;
}

/** 把 epoch 秒转成 YYYY-MM-DD（UTC），作为按天聚合的 key。 */
function toDayKey(epochSecs: number): string {
  const d = new Date(epochSecs * 1000);
  const y = d.getUTCFullYear();
  const m = String(d.getUTCMonth() + 1).padStart(2, "0");
  const day = String(d.getUTCDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

/** 把日期 key 转成本地化标签（用于 tooltip）。 */
function toDateLabel(dayKey: string): string {
  const [y, m, d] = dayKey.split("-").map(Number);
  if (y === undefined || m === undefined || d === undefined) {
    return dayKey;
  }
  const date = new Date(Date.UTC(y, m - 1, d));
  return date.toLocaleDateString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
    timeZone: "UTC",
  });
}

/** 按天聚合事件。 */
const dayMap = computed(() => {
  const map = new Map<string, DayBucket>();
  for (const event of props.events) {
    const key = toDayKey(event.timestampEpochSecs);
    let bucket = map.get(key);
    if (bucket === undefined) {
      bucket = {
        dateKey: key,
        dateLabel: toDateLabel(key),
        total: 0,
        allowed: 0,
        rejected: 0,
      };
      map.set(key, bucket);
    }
    bucket.total++;
    if (event.result === "allowed") {
      bucket.allowed++;
    } else if (event.result === "rejected") {
      bucket.rejected++;
    }
  }
  return map;
});

/** 生成最近 N 周的日期网格（按列=周、行=星期排列）。 */
interface GraphCell {
  dayKey: string;
  dateLabel: string;
  bucket: DayBucket | null;
  /** 0 = 无事件，1-4 按数量分档。 */
  level: 0 | 1 | 2 | 3 | 4;
  /** 主导色：allowed / rejected / unknown。 */
  dominant: "allowed" | "rejected" | "unknown";
}

const graphColumns = computed<GraphCell[][]>(() => {
  const today = new Date();
  today.setUTCHours(0, 0, 0, 0);

  // 找到本周的周日作为最后一列的结尾
  const todayDay = today.getUTCDay(); // 0=Sun
  const end = new Date(today);
  end.setUTCDate(today.getUTCDate() - todayDay + 6); // 本周六
  // 往前推 weeks 周
  const totalDays = props.weeks * 7;
  const start = new Date(end);
  start.setUTCDate(end.getUTCDate() - totalDays + 1);

  const columns: GraphCell[][] = [];
  const cursor = new Date(start);

  while (cursor <= end) {
    const column: GraphCell[] = [];
    for (let row = 0; row < 7; row++) {
      if (cursor > end) {
        break;
      }
      const y = cursor.getUTCFullYear();
      const m = String(cursor.getUTCMonth() + 1).padStart(2, "0");
      const d = String(cursor.getUTCDate()).padStart(2, "0");
      const dayKey = `${y}-${m}-${d}`;
      const bucket = dayMap.value.get(dayKey) ?? null;

      let level: GraphCell["level"] = 0;
      let dominant: GraphCell["dominant"] = "unknown";

      if (bucket && bucket.total > 0) {
        // 分档：1=1, 2=2-3, 3=4-6, 4=7+
        if (bucket.total >= 7) {
          level = 4;
        } else if (bucket.total >= 4) {
          level = 3;
        } else if (bucket.total >= 2) {
          level = 2;
        } else {
          level = 1;
        }
        // 主导色：拒绝优先（安全视图），否则放行
        if (bucket.rejected > 0 && bucket.rejected >= bucket.allowed) {
          dominant = "rejected";
        } else if (bucket.allowed > 0) {
          dominant = "allowed";
        } else {
          dominant = "unknown";
        }
      }

      column.push({
        dayKey,
        dateLabel: toDateLabel(dayKey),
        bucket,
        level,
        dominant,
      });
      cursor.setUTCDate(cursor.getUTCDate() + 1);
    }
    if (column.length > 0) {
      columns.push(column);
    }
  }

  return columns;
});

const CELL_LEVEL_CLASSES: Record<
  GraphCell["level"],
  Record<GraphCell["dominant"], string>
> = {
  0: {
    allowed: "bg-line-soft",
    rejected: "bg-line-soft",
    unknown: "bg-line-soft",
  },
  1: {
    allowed: "bg-success-100",
    rejected: "bg-danger-100",
    unknown: "bg-canvas",
  },
  2: {
    allowed: "bg-success-200",
    rejected: "bg-danger-200",
    unknown: "bg-canvas",
  },
  3: {
    allowed: "bg-success-600/70",
    rejected: "bg-danger-600/70",
    unknown: "bg-ink-subtle",
  },
  4: {
    allowed: "bg-success-600",
    rejected: "bg-danger-600",
    unknown: "bg-ink-muted",
  },
};

/**
 * 格子固定尺寸（px）：与 GitHub 一致，10px 方块 + 3px 间距。
 *
 * 常量集中定义，使月份标签的偏移量与网格列宽保持同步。
 */
const CELL_SIZE = 10;
const CELL_GAP = 3;
/** 一列占的水平空间（含右侧间距）。 */
const COL_PITCH = CELL_SIZE + CELL_GAP;

/** 月份标签：只在列首日期的月份变化时显示。 */
const monthLabels = computed<{ text: string; left: number }[]>(() => {
  const labels: { text: string; left: number }[] = [];
  let lastMonth = -1;
  graphColumns.value.forEach((column, colIndex) => {
    const firstCell = column[0];
    if (firstCell) {
      const [, m] = firstCell.dayKey.split("-").map(Number);
      if (m !== undefined && m !== lastMonth) {
        const date = new Date(firstCell.dayKey + "T00:00:00Z");
        labels.push({
          text: date.toLocaleDateString(undefined, {
            month: "short",
            timeZone: "UTC",
          }),
          left: colIndex * COL_PITCH,
        });
        lastMonth = m;
      }
    }
  });
  return labels;
});

/** 星期标签：只在 Mon / Wed / Fri 显示（与 GitHub 一致）。 */
const WEEKDAY_LABELS: Record<number, string> = {
  1: "dashboard.activityWeekdayMon",
  3: "dashboard.activityWeekdayWed",
  5: "dashboard.activityWeekdayFri",
};

/** 取第 row 行（0=Sun）的星期标签文本；无标签的行返回空字符串。 */
function weekdayText(row: number): string {
  const key = WEEKDAY_LABELS[row];
  return key === undefined ? "" : t(key);
}

/** 统计摘要：放行与拒绝计数，展示在图例右侧。 */
const summary = computed(() => {
  let totalAllowed = 0;
  let totalRejected = 0;
  for (const bucket of dayMap.value.values()) {
    totalAllowed += bucket.allowed;
    totalRejected += bucket.rejected;
  }
  return { totalAllowed, totalRejected };
});
</script>

<template>
  <div class="push-activity-graph">
    <!-- 热力图主体：固定格子尺寸 + 星期标签列 + 横向滚动 -->
    <div class="overflow-x-auto">
      <div class="inline-flex gap-2">
        <!-- 星期标签列 -->
        <div
          class="flex shrink-0 flex-col"
          :style="{ gap: `${CELL_GAP}px` }"
          aria-hidden="true"
        >
          <div
            v-for="row in 7"
            :key="row"
            :style="{ height: `${CELL_SIZE}px`, lineHeight: `${CELL_SIZE}px` }"
            class="text-right text-micro leading-none text-ink-subtle"
          >
            {{ weekdayText(row - 1) }}
          </div>
        </div>

        <!-- 右侧：月份标签 + 网格 -->
        <div class="flex flex-col gap-1.5">
          <!-- 月份标签行 -->
          <div
            class="relative"
            :style="{ height: '14px' }"
          >
            <div
              v-for="(label, i) in monthLabels"
              :key="i"
              class="absolute top-0 whitespace-nowrap text-micro leading-none text-ink-subtle"
              :style="{ left: `${label.left}px` }"
            >
              {{ label.text }}
            </div>
          </div>

          <!-- 网格 -->
          <div class="flex">
            <div
              v-for="(column, colIndex) in graphColumns"
              :key="colIndex"
              class="flex flex-col"
              :style="{ gap: `${CELL_GAP}px`, marginRight: colIndex === graphColumns.length - 1 ? '0' : `${CELL_GAP}px` }"
            >
              <div
                v-for="(cell, rowIndex) in column"
                :key="rowIndex"
                :style="{ width: `${CELL_SIZE}px`, height: `${CELL_SIZE}px` }"
                class="rounded-xs transition-colors duration-150"
                :class="CELL_LEVEL_CLASSES[cell.level][cell.dominant]"
                :title="cell.bucket
                  ? `${cell.dateLabel}: ${cell.bucket.total} ${t('dashboard.activityEvents')} (${cell.bucket.allowed} ${t('dashboard.activityAllowedShort')} / ${cell.bucket.rejected} ${t('dashboard.activityRejectedShort')})`
                  : `${cell.dateLabel}: ${t('dashboard.activityNoEvents')}`
                "
              />
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 图例 + 统计：左侧色块图例，右侧放行/拒绝计数 -->
    <div class="mt-2 flex flex-wrap items-center justify-between gap-x-4 gap-y-1">
      <div class="flex items-center gap-1.5">
        <span class="text-micro text-ink-subtle">{{ t("dashboard.activityLess") }}</span>
        <span
          class="size-2.5 rounded-xs bg-line-soft"
          aria-hidden="true"
        />
        <span
          class="size-2.5 rounded-xs bg-success-100"
          aria-hidden="true"
        />
        <span
          class="size-2.5 rounded-xs bg-success-200"
          aria-hidden="true"
        />
        <span
          class="size-2.5 rounded-xs bg-success-600/70"
          aria-hidden="true"
        />
        <span
          class="size-2.5 rounded-xs bg-success-600"
          aria-hidden="true"
        />
        <span class="text-micro text-ink-subtle">{{ t("dashboard.activityMore") }}</span>
      </div>
      <div class="flex items-center gap-3">
        <span
          v-if="summary.totalAllowed > 0"
          class="inline-flex items-center gap-1 text-micro text-ink-subtle"
        >
          <span
            class="size-2.5 rounded-xs bg-success-600"
            aria-hidden="true"
          />
          {{ t("dashboard.activityAllowed", { count: summary.totalAllowed }) }}
        </span>
        <span
          v-if="summary.totalRejected > 0"
          class="inline-flex items-center gap-1 text-micro text-ink-subtle"
        >
          <span
            class="size-2.5 rounded-xs bg-danger-600"
            aria-hidden="true"
          />
          {{ t("dashboard.activityRejected", { count: summary.totalRejected }) }}
        </span>
      </div>
    </div>
  </div>
</template>
