<script setup lang="ts">
/**
 * 单个仓库的 remote 快照：只展示后端已脱敏的 push / fetch URL。
 *
 * 快照由 Rust 重新读取（不做网络探测）；这里只发出刷新请求并原样展示结果。
 */
import { useI18n } from "vue-i18n";
import type { RemoteSnapshot } from "../../api";
import PathText from "../ui/PathText.vue";

defineProps<{
  /** 该仓库的 remote 快照；URL 已由 Rust 侧脱敏。 */
  remotes: RemoteSnapshot[];
  busy: boolean;
}>();

const emit = defineEmits<{
  sync: [];
}>();

const { t } = useI18n();
</script>

<template>
  <div class="grid gap-1.5">
    <div class="flex items-center justify-between gap-2">
      <p class="m-0 text-meta font-medium text-ink">
        {{ t("policies.remoteSnapshotTitle") }}
      </p>
      <el-button
        size="small"
        :disabled="busy"
        :loading="busy"
        data-sync-remotes
        @click="emit('sync')"
      >
        {{ busy ? t("policies.syncingRemotes") : t("policies.syncRemotes") }}
      </el-button>
    </div>
    <ul
      v-if="remotes.length > 0"
      class="m-0 list-none p-0"
    >
      <li
        v-for="remote in remotes"
        :key="remote.name"
        class="flex flex-wrap items-center gap-2 py-0.5 text-caption text-ink-muted"
        data-remote-row
      >
        <span class="font-medium text-ink">{{ remote.name }}</span>
        <span class="text-ink-subtle">{{ t("policies.pushUrlLabel") }}</span>
        <PathText :path="remote.url" />
        <span
          class="text-ink-subtle"
          data-remote-fetch-url
        >
          {{
            remote.fetchUrl
              ? `${t("policies.fetchUrlLabel")} ${remote.fetchUrl}`
              : t("policies.fetchUrlSameAsPush")
          }}
        </span>
      </li>
    </ul>
    <p
      v-else
      class="m-0 text-caption leading-relaxed text-ink-muted"
    >
      {{ t("policies.noRemotes") }}
    </p>
    <p
      v-if="remotes.length > 0"
      class="m-0 text-caption leading-relaxed text-ink-subtle"
    >
      {{ t("policies.remoteUrlChanged") }}
    </p>
  </div>
</template>