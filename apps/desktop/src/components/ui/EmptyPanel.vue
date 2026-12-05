<script setup lang="ts">
/**
 * 空态：标题 + 说明 + 可选动作。
 *
 * 用于「当前没有待确认推送」「还没有登记仓库」这类需要解释边界的场景，
 * 因此保留标题与正文两行，而不是只用一句 description。
 * 图标放在柔和的圆形背景里，让空状态更友好。
 */
defineProps<{ title: string; description?: string }>();
</script>

<template>
  <div
    class="grid place-items-center gap-3 rounded-lg border border-dashed border-line bg-canvas/50 px-4 py-10 text-center"
  >
    <div
      v-if="$slots.icon"
      class="grid size-12 place-items-center rounded-full bg-brand-50 text-brand-600"
      aria-hidden="true"
    >
      <el-icon class="text-2xl">
        <slot name="icon" />
      </el-icon>
    </div>
    <p class="m-0 text-sm font-medium text-ink">
      {{ title }}
    </p>
    <p
      v-if="description"
      class="m-0 max-w-xl text-meta leading-relaxed text-ink-muted"
    >
      {{ description }}
    </p>
    <div
      v-if="$slots.default"
      class="mt-1 flex flex-wrap items-center justify-center gap-2"
    >
      <slot />
    </div>
  </div>
</template>
