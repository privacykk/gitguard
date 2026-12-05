<script setup lang="ts">
/**
 * 总览的推送活动卡：热力图 + 「查看操作日志」入口。
 *
 * 审计事件由视图读取（首页自行读审计日志，不依赖 App.vue 传 props），
 * 这里只负责展示；读取失败时传入空数组即可。
 */
import { useI18n } from "vue-i18n";
import type { AuditEvent } from "../../api";
import PushActivityGraph from "../ui/PushActivityGraph.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

defineProps<{ events: AuditEvent[] }>();

const emit = defineEmits<{ openAudit: [] }>();

const { t } = useI18n();

function requestAudit(): void {
  emit("openAudit");
}
</script>

<template>
  <SurfaceCard
    :title="t('dashboard.activityTitle')"
    :description="t('dashboard.activityHint')"
    class="mb-3"
  >
    <PushActivityGraph :events="events" />
    <template #actions>
      <el-button
        size="small"
        @click="requestAudit"
      >
        {{ t("dashboard.viewAudit") }}
      </el-button>
    </template>
  </SurfaceCard>
</template>