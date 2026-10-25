<script setup lang="ts">
/**
 * 身份管理：登记用于匹配推送提交的 committer 身份，并明确它与远端认证的边界。
 *
 * 界面只发命令并展示后端返回的配置；是否放行始终由 Rust 策略层判断。
 * 「禁止推送」开关只写入全局禁止清单，真正的拒绝发生在策略求值时。
 * 状态（启用/停用）、默认身份与引用面都是配置层概念：它们不写 Git 配置。
 */
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Identity, Settings } from "../api";
import {
  toIdentityStatusMessageKey,
  toIdentityStatusTone,
  type StatusTone,
} from "../statusCodes";
import CardGrid from "../components/ui/CardGrid.vue";
import EmptyPanel from "../components/ui/EmptyPanel.vue";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
import SettingRow from "../components/ui/SettingRow.vue";
import StatusTag from "../components/ui/StatusTag.vue";
import SurfaceCard from "../components/ui/SurfaceCard.vue";

const props = defineProps<{
  settings: Settings | null;
  busy: boolean;
}>();

const emit = defineEmits<{
  saveIdentity: [
    identityId: string | null,
    label: string,
    name: string,
    email: string,
  ];
  removeIdentity: [identityId: string, replacementId: string | null];
  setDenied: [identityId: string, denied: boolean];
  setStatus: [identityId: string, status: "active" | "disabled"];
  setDefault: [identityId: string | null];
}>();

const { t } = useI18n();

/** 表单草稿；editingId 为 null 表示新增，否则编辑既有身份。 */
const editingId = ref<string | null>(null);
const labelInput = ref("");
const nameInput = ref("");
const emailInput = ref("");
/** 删除时需要换绑：pendingRemoval 非空表示正在等用户确认。 */
const pendingRemoval = ref<Identity | null>(null);
/** 接管绑定的身份 id；空串表示还没选（用空串而不是 null，避免 el-select 的类型分叉）。 */
const replacementId = ref("");

const settingsReady = computed(() => props.settings !== null);
const identities = computed(() => props.settings?.identities ?? []);
const defaultIdentityId = computed(
  () => props.settings?.global.defaultIdentityId ?? null,
);
/** 当前全局默认身份；只有「继承模式」的仓库会用到它。 */
const defaultIdentity = computed(() =>
  identities.value.find(
    (identity) => identity.identityId === defaultIdentityId.value,
  ) ?? null,
);
const isEditing = computed(() => editingId.value !== null);
const editingIdentity = computed(() =>
  identities.value.find((identity) => identity.identityId === editingId.value) ?? null,
);
const canSave = computed(
  () => nameInput.value.trim().length > 0 && emailInput.value.trim().length > 0,
);
/** 能接管的身份：已启用、不是待删除的那个。 */
const replacementCandidates = computed(() => {
  const pending = pendingRemoval.value;
  if (pending === null) {
    return [];
  }
  return identities.value.filter(
    (identity) => identity.status === "active" && identity.identityId !== pending.identityId,
  );
});
/** 被引用或本身就是默认身份时，删除必须先拿到一个接管者。 */
const removalNeedsReplacement = computed(() => {
  const pending = pendingRemoval.value;
  return pending !== null && (pending.referencedRepoCount > 0 || pending.isDefault);
});
const canConfirmRemoval = computed(
  () => !removalNeedsReplacement.value || replacementId.value !== "",
);

function startCreate(): void {
  editingId.value = null;
  labelInput.value = "";
  nameInput.value = "";
  emailInput.value = "";
}

function startEdit(identity: Identity): void {
  editingId.value = identity.identityId;
  labelInput.value = identity.label;
  nameInput.value = identity.name;
  emailInput.value = identity.email;
}

function cancelEdit(): void {
  startCreate();
}

function submit(): void {
  if (!canSave.value || props.busy) {
    return;
  }
  emit(
    "saveIdentity",
    editingId.value,
    labelInput.value.trim(),
    nameInput.value.trim(),
    emailInput.value.trim(),
  );
  // 成功后 App.vue 会重载设置；这里只在提交后把表单复位为「新增」模式。
  if (editingId.value !== null) {
    startCreate();
  }
}

/** 开关只发出请求，真实禁止状态始终来自 Rust 返回的配置。 */
function requestDenied(identityId: string, denied: string | number | boolean): void {
  if (typeof denied !== "boolean") {
    return;
  }
  emit("setDenied", identityId, denied);
}

function requestStatus(identity: Identity): void {
  if (props.busy) {
    return;
  }
  emit("setStatus", identity.identityId, identity.status === "active" ? "disabled" : "active");
}

function requestDefault(identity: Identity): void {
  if (props.busy) {
    return;
  }
  emit("setDefault", identity.isDefault ? null : identity.identityId);
}

/** 打开删除确认；需要换绑时先选一个接管身份。 */
function requestRemove(identity: Identity): void {
  if (props.busy) {
    return;
  }
  pendingRemoval.value = identity;
  replacementId.value = "";
}

function cancelRemove(): void {
  pendingRemoval.value = null;
  replacementId.value = "";
}

function confirmRemove(): void {
  const pending = pendingRemoval.value;
  if (pending === null || props.busy || !canConfirmRemoval.value) {
    return;
  }
  emit(
    "removeIdentity",
    pending.identityId,
    removalNeedsReplacement.value ? replacementId.value : null,
  );
  if (editingId.value === pending.identityId) {
    startCreate();
  }
  cancelRemove();
}

/** 身份在界面上的可读名字：优先展示名，其次 Git 用户名。 */
function identityTitle(identity: Identity): string {
  return identity.label || identity.name;
}

/** 列表行上的状态文案与色调；未知状态按「已停用」展示，不猜成可用。 */
function statusLabel(identity: Identity): string {
  return t(toIdentityStatusMessageKey(identity.status));
}

function statusTone(identity: Identity): StatusTone {
  return toIdentityStatusTone(identity.status);
}
</script>

<template>
  <section aria-labelledby="identities-title">
    <PageHeader
      title-id="identities-title"
      :title="t('identities.title')"
      :subtitle="t('identities.subtitle')"
    />

    <NoticeBanner
      v-if="!settingsReady"
      type="warning"
      :description="t('common.loadFailed')"
      class="mb-4"
    />

    <CardGrid min="24rem">
      <SurfaceCard :title="t('identities.listTitle')">
        <ul
          v-if="identities.length > 0"
          class="m-0 grid list-none gap-2 p-0"
        >
          <li
            v-for="identity in identities"
            :key="identity.identityId"
            class="grid gap-2 rounded-lg border border-line-soft bg-canvas/40 p-3"
            data-identity-row
          >
            <div class="flex flex-wrap items-center justify-between gap-3">
              <div class="min-w-0">
                <p class="m-0 flex flex-wrap items-center gap-2 text-sm font-medium text-ink">
                  {{ identityTitle(identity) }}
                  <StatusTag
                    :label="statusLabel(identity)"
                    :tone="statusTone(identity)"
                    data-identity-status
                  />
                  <StatusTag
                    v-if="identity.isDefault"
                    :label="t('identities.defaultTag')"
                    tone="info"
                    data-identity-default-tag
                  />
                  <el-tag
                    :type="identity.denied ? 'danger' : 'success'"
                    size="small"
                    effect="plain"
                    round
                    disable-transitions
                  >
                    {{ identity.denied ? t("identities.deniedTag") : t("identities.allowedTag") }}
                  </el-tag>
                </p>
                <p class="mt-1 text-caption text-ink-muted">
                  {{ identity.name }} &lt;{{ identity.email }}&gt;
                </p>
                <p
                  class="mt-0.5 text-caption text-ink-subtle"
                  data-identity-references
                >
                  {{
                    identity.referencedRepoCount > 0
                      ? t("identities.referencedCount", { count: identity.referencedRepoCount })
                      : t("identities.unreferenced")
                  }}
                </p>
              </div>
              <div class="flex shrink-0 flex-wrap items-center gap-2">
                <el-button
                  size="small"
                  :disabled="busy"
                  data-identity-edit
                  @click="startEdit(identity)"
                >
                  {{ t("identities.editButton") }}
                </el-button>
                <el-button
                  size="small"
                  :disabled="busy"
                  data-identity-default
                  @click="requestDefault(identity)"
                >
                  {{ identity.isDefault ? t("identities.unsetDefaultButton") : t("identities.setDefaultButton") }}
                </el-button>
                <el-button
                  size="small"
                  :disabled="busy"
                  data-identity-toggle-status
                  @click="requestStatus(identity)"
                >
                  {{ identity.status === "active" ? t("identities.disableButton") : t("identities.enableButton") }}
                </el-button>
                <el-button
                  size="small"
                  type="danger"
                  plain
                  :disabled="busy"
                  data-identity-remove
                  @click="requestRemove(identity)"
                >
                  {{ t("identities.deleteButton") }}
                </el-button>
              </div>
            </div>
            <SettingRow
              class="border-t border-line-soft pt-2"
              :label="t('identities.denyLabel')"
            >
              <el-switch
                :model-value="identity.denied"
                :disabled="busy"
                :aria-label="t('identities.denyLabel')"
                data-identity-deny
                @update:model-value="requestDenied(identity.identityId, $event)"
              />
            </SettingRow>
          </li>
        </ul>
        <EmptyPanel
          v-else-if="!settingsReady"
          :title="t('common.loadFailed')"
        />
        <EmptyPanel
          v-else
          :title="t('identities.empty')"
        />

        <div
          v-if="pendingRemoval"
          class="mt-3 grid gap-2 rounded-lg border border-line bg-canvas/40 p-3"
          data-identity-replace
        >
          <p class="m-0 text-meta font-medium text-ink">
            {{
              removalNeedsReplacement
                ? t("identities.replaceTitle")
                : identityTitle(pendingRemoval)
            }}
          </p>
          <p
            class="m-0 text-caption leading-relaxed text-ink-muted"
            data-identity-replace-hint
          >
            {{
              removalNeedsReplacement
                ? t("identities.replaceHint")
                : t("identities.deleteHint")
            }}
          </p>

          <label
            v-if="removalNeedsReplacement"
            class="grid gap-1.5"
            for="identity-replacement"
          >
            <span class="text-meta font-medium text-ink">
              {{ t("identities.replaceLabel") }}
            </span>
            <el-select
              id="identity-replacement"
              v-model="replacementId"
              :placeholder="t('identities.replacePlaceholder')"
              :disabled="busy || replacementCandidates.length === 0"
              class="w-full"
              data-identity-replace-select
            >
              <el-option
                v-for="candidate in replacementCandidates"
                :key="candidate.identityId"
                :label="`${identityTitle(candidate)} <${candidate.email}>`"
                :value="candidate.identityId"
                :data-identity-replace-option="candidate.identityId"
              />
            </el-select>
          </label>
          <p
            v-if="removalNeedsReplacement && replacementCandidates.length === 0"
            class="m-0 text-caption text-ink-subtle"
            data-identity-replace-empty
          >
            {{ t("identities.replaceNoCandidate") }}
          </p>

          <div class="flex flex-wrap items-center gap-2">
            <el-button
              type="danger"
              size="small"
              :disabled="busy || !canConfirmRemoval"
              data-identity-replace-confirm
              @click="confirmRemove"
            >
              {{ t("identities.replaceConfirm") }}
            </el-button>
            <el-button
              size="small"
              :disabled="busy"
              data-identity-replace-cancel
              @click="cancelRemove"
            >
              {{ t("identities.replaceCancel") }}
            </el-button>
          </div>
        </div>

        <p
          v-if="identities.length > 0"
          class="m-0 mt-3 text-caption leading-relaxed text-ink-subtle"
        >
          {{ t("identities.defaultHint") }}
        </p>
        <p
          v-if="identities.length > 0"
          class="m-0 mt-1 text-caption leading-relaxed text-ink-muted"
          data-identity-current-default
        >
          {{
            defaultIdentity
              ? t("identities.currentDefault", {
                identity: identityTitle(defaultIdentity),
              })
              : t("identities.noDefault")
          }}
        </p>
      </SurfaceCard>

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
              v-model="labelInput"
              :placeholder="t('identities.labelPlaceholder')"
              :disabled="busy"
              clearable
              spellcheck="false"
              autocomplete="off"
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
              v-model="nameInput"
              :placeholder="t('identities.namePlaceholder')"
              :disabled="busy"
              clearable
              spellcheck="false"
              autocomplete="off"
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
              v-model="emailInput"
              :placeholder="t('identities.emailPlaceholder')"
              :disabled="busy"
              clearable
              spellcheck="false"
              autocomplete="off"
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

      <SurfaceCard
        :title="t('identities.boundaryTitle')"
        tone="brand"
        roomy
      >
        <p class="m-0 text-meta leading-relaxed text-ink">
          {{ t("identities.boundaryBody") }}
        </p>
      </SurfaceCard>
    </CardGrid>
  </section>
</template>
