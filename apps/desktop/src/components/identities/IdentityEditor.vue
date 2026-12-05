<script setup lang="ts">
/**
 * 身份表单卡：新增或编辑一条提交身份。
 *
 * 输入值由视图持有（通过 `label` / `name` / `email` 与 `update:*` 事件同步），
 * 因为提交成功后视图要把表单复位成「新增」模式；这里只判断能否提交。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Identity } from "../../api";
import SurfaceCard from "../ui/SurfaceCard.vue";

const props = defineProps<{
  label: string;
  name: string;
  email: string;
  busy: boolean;
  isEditing: boolean;
  editingIdentity: Identity | null;
}>();

const emit = defineEmits<{
  updateLabel: [value: string];
  updateName: [value: string];
  updateEmail: [value: string];
  save: [label: string, name: string, email: string];
  cancel: [];
}>();

const { t } = useI18n();

const canSave = computed(
  () => props.name.trim().length > 0 && props.email.trim().length > 0,
);

function updateLabel(value: string): void {
  emit("updateLabel", value);
}

function updateName(value: string): void {
  emit("updateName", value);
}

function updateEmail(value: string): void {
  emit("updateEmail", value);
}

function submit(): void {
  if (!canSave.value || props.busy) {
    return;
  }
  emit("save", props.label.trim(), props.name.trim(), props.email.trim());
}

function cancelEdit(): void {
  emit("cancel");
}
</script>

<template>
  <SurfaceCard :title="isEditing ? t('identities.editTitle') : t('identities.addTitle')">
    <form
      class="grid gap-3"
      data-identity-form
      @submit.prevent="submit"
    >
      <label
        class="grid gap-1.5"
        for="identity-label"
      >
        <span class="text-meta font-medium text-ink">
          {{ t("identities.labelLabel") }}
        </span>
        <el-input
          id="identity-label"
          :model-value="label"
          :placeholder="t('identities.labelPlaceholder')"
          :disabled="busy"
          clearable
          spellcheck="false"
          autocomplete="off"
          @update:model-value="updateLabel"
        />
      </label>

      <label
        class="grid gap-1.5"
        for="identity-name"
      >
        <span class="text-meta font-medium text-ink">
          {{ t("identities.nameLabel") }}
        </span>
        <el-input
          id="identity-name"
          :model-value="name"
          :placeholder="t('identities.namePlaceholder')"
          :disabled="busy"
          clearable
          spellcheck="false"
          autocomplete="off"
          @update:model-value="updateName"
        />
      </label>

      <label
        class="grid gap-1.5"
        for="identity-email"
      >
        <span class="text-meta font-medium text-ink">
          {{ t("identities.emailLabel") }}
        </span>
        <el-input
          id="identity-email"
          :model-value="email"
          :placeholder="t('identities.emailPlaceholder')"
          :disabled="busy"
          clearable
          spellcheck="false"
          autocomplete="off"
          @update:model-value="updateEmail"
        />
      </label>

      <div class="flex flex-wrap items-center gap-2">
        <el-button
          type="primary"
          native-type="submit"
          :disabled="!canSave || busy"
          :loading="busy"
          data-identity-save
        >
          {{ busy ? t("identities.saving") : isEditing ? t("identities.saveButton") : t("identities.createButton") }}
        </el-button>
        <el-button
          v-if="isEditing"
          :disabled="busy"
          data-identity-cancel
          @click="cancelEdit"
        >
          {{ t("identities.cancelButton") }}
        </el-button>
      </div>

      <p class="m-0 text-caption leading-relaxed text-ink-muted">
        {{ t("identities.emailHint") }}
      </p>
      <p
        v-if="isEditing && editingIdentity"
        class="m-0 text-caption leading-relaxed text-ink-muted"
        data-identity-impact
      >
        {{ t("identities.editImpactHint", { count: editingIdentity.referencedRepoCount }) }}
      </p>
      <p
        v-if="isEditing"
        class="m-0 text-caption leading-relaxed text-ink-muted"
      >
        {{ t("identities.deleteHint") }}
      </p>
    </form>
  </SurfaceCard>
</template>