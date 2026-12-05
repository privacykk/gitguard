<script setup lang="ts">
/**
 * 总览的仓库预览卡：最多三条已登记仓库 + 「管理」入口。
 *
 * 只读预览：开关与移除都在仓库管理页完成，这里不发出任何写命令。
 */
import { useI18n } from "vue-i18n";
import type { RepositorySettings } from "../../api";
import EmptyPanel from "../ui/EmptyPanel.vue";
import RepoRow from "../ui/RepoRow.vue";
import SurfaceCard from "../ui/SurfaceCard.vue";

defineProps<{ repositories: RepositorySettings[]; settingsReady: boolean }>();

const emit = defineEmits<{ manage: [] }>();

const { t } = useI18n();

function requestManage(): void {
  emit("manage");
}
</script>

<template>
  <SurfaceCard :title="t('dashboard.repositoriesTitle')">
    <ul
      v-if="repositories.length > 0"
      class="m-0 list-none p-0"
    >
      <RepoRow
        v-for="repository in repositories"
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
        @click="requestManage"
      >
        {{ t("common.manage") }}
      </el-button>
    </template>
  </SurfaceCard>
</template>