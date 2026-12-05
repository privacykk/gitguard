<script setup lang="ts">
/**
 * 身份管理：登记用于匹配推送提交的 committer 身份，并明确它与远端认证的边界。
 *
 * 界面只发命令并展示后端返回的配置；是否放行始终由 Rust 策略层判断。
 * 「禁止推送」开关只写入全局禁止清单，真正的拒绝发生在策略求值时。
 * 状态（启用/停用）、默认身份与引用面都是配置层概念：它们不写 Git 配置。
 * 列表行、表单与「接管绑定」面板拆到 `components/identities/`。
 */
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { Identity, Settings } from "../api";
import IdentityEditor from "../components/identities/IdentityEditor.vue";
import IdentityReplaceDialog from "../components/identities/IdentityReplaceDialog.vue";
import IdentityRow from "../components/identities/IdentityRow.vue";
import { identityTitle } from "../components/identities/identityTitle";
import CardGrid from "../components/ui/CardGrid.vue";
import EmptyPanel from "../components/ui/EmptyPanel.vue";
import NoticeBanner from "../components/ui/NoticeBanner.vue";
import PageHeader from "../components/ui/PageHeader.vue";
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

function submit(label: string, name: string, email: string): void {
  emit("saveIdentity", editingId.value, label, name, email);
  // 成功后 App.vue 会重载设置；这里只在提交后把表单复位为「新增」模式。
  if (editingId.value !== null) {
    startCreate();
  }
}

function updateLabel(value: string): void {
  labelInput.value = value;
}

function updateName(value: string): void {
  nameInput.value = value;
}

function updateEmail(value: string): void {
  emailInput.value = value;
}

/** 开关只发出请求，真实禁止状态始终来自 Rust 返回的配置。 */
function requestDenied(identityId: string, denied: boolean): void {
  emit("setDenied", identityId, denied);
}

function requestStatus(identity: Identity): void {
  emit(
    "setStatus",
    identity.identityId,
    identity.status === "active" ? "disabled" : "active",
  );
}

function requestDefault(identity: Identity): void {
  emit("setDefault", identity.isDefault ? null : identity.identityId);
}

/** 打开删除确认；需要换绑时由面板先选一个接管身份。 */
function requestRemove(identity: Identity): void {
  pendingRemoval.value = identity;
  replacementId.value = "";
}

function updateReplacement(value: string): void {
  replacementId.value = value;
}

function cancelRemove(): void {
  pendingRemoval.value = null;
  replacementId.value = "";
}

function confirmRemove(nextReplacement: string | null): void {
  const pending = pendingRemoval.value;
  if (pending === null) {
    return;
  }
  emit("removeIdentity", pending.identityId, nextReplacement);
  if (editingId.value === pending.identityId) {
    startCreate();
  }
  cancelRemove();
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
          <IdentityRow
            v-for="identity in identities"
            :key="identity.identityId"
            :identity="identity"
            :busy="busy"
            @edit="startEdit"
            @toggle-default="requestDefault"
            @toggle-status="requestStatus"
            @remove="requestRemove"
            @denied="requestDenied"
          />
        </ul>
        <EmptyPanel
          v-else-if="!settingsReady"
          :title="t('common.loadFailed')"
        />
        <EmptyPanel
          v-else
          :title="t('identities.empty')"
        />

        <IdentityReplaceDialog
          v-if="pendingRemoval"
          :pending="pendingRemoval"
          :identities="identities"
          :replacement-id="replacementId"
          :busy="busy"
          @update-replacement-id="updateReplacement"
          @confirm="confirmRemove"
          @cancel="cancelRemove"
        />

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

      <IdentityEditor
        :label="labelInput"
        :name="nameInput"
        :email="emailInput"
        :busy="busy"
        :is-editing="isEditing"
        :editing-identity="editingIdentity"
        @update-label="updateLabel"
        @update-name="updateName"
        @update-email="updateEmail"
        @save="submit"
        @cancel="cancelEdit"
      />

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