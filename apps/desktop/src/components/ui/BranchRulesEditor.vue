<script setup lang="ts">
/**
 * 分支规则编辑器：为单个仓库维护一份本地草稿，保存时整体提交给 Rust。
 *
 * 组件按规则内容 `key` 挂载，因此设置重载后会从最新配置重新初始化草稿；
 * 决策只允许 allow / deny / confirm 三值，点击循环切换（不引入 el-select）。
 * 真正的优先级判定在 Rust 策略层，这里只负责形状化的输入与提交。
 */
import { computed, reactive } from "vue";
import { useI18n } from "vue-i18n";
import type { BranchDecisionCode, BranchRule } from "../../api";

const props = defineProps<{
    rules: BranchRule[];
    busy: boolean;
}>();

const emit = defineEmits<{
    save: [rules: BranchRule[]];
}>();

const { t } = useI18n();

const DECISION_CYCLE: readonly BranchDecisionCode[] = [
    "allow",
    "deny",
    "confirm",
];

/** 本地草稿：进入编辑态后才允许提交，避免空表单误清已有规则。 */
const draft = reactive<BranchRule[]>(
    props.rules.map((rule) => ({ pattern: rule.pattern, decision: rule.decision })),
);
const dirty = computed(() => {
    if (draft.length !== props.rules.length) {
        return true;
    }
    return draft.some((rule, index) => {
        const original = props.rules[index];
        return (
            original === undefined ||
            rule.pattern !== original.pattern ||
            rule.decision !== original.decision
        );
    });
});

const DECISION_LABELS: Record<BranchDecisionCode, () => string> = {
    allow: () => t("policies.decisionAllow"),
    deny: () => t("policies.decisionDeny"),
    confirm: () => t("policies.decisionConfirm"),
};

const DECISION_TONES: Record<BranchDecisionCode, "success" | "danger" | "warning"> =
{
    allow: "success",
    deny: "danger",
    confirm: "warning",
};

function addRule(): void {
    draft.push({ pattern: "", decision: "confirm" });
}

function removeRule(index: number): void {
    draft.splice(index, 1);
}

function cycleDecision(rule: BranchRule): void {
    const next =
        DECISION_CYCLE[
        (DECISION_CYCLE.indexOf(rule.decision) + 1) % DECISION_CYCLE.length
        ] ?? "confirm";
    rule.decision = next;
}

function canSaveRule(rule: BranchRule): boolean {
    return rule.pattern.trim().length > 0;
}

function submit(): void {
    if (props.busy || !dirty.value) {
        return;
    }
    emit(
        "save",
        draft
            .filter((rule) => canSaveRule(rule))
            .map((rule) => ({ pattern: rule.pattern.trim(), decision: rule.decision })),
    );
}
</script>

<template>
  <div class="grid gap-2">
    <p
      v-if="draft.length === 0"
      class="m-0 text-caption leading-relaxed text-ink-muted"
    >
      {{ t("policies.noRules") }}
    </p>

    <ul
      v-else
      class="m-0 list-none p-0"
    >
      <li
        v-for="(rule, index) in draft"
        :key="index"
        class="flex flex-wrap items-center gap-2 py-1.5"
        data-branch-rule-row
      >
        <el-input
          v-model="rule.pattern"
          size="small"
          class="min-w-0 flex-1"
          :placeholder="t('policies.branchPatternPlaceholder')"
          :disabled="busy"
          spellcheck="false"
          autocomplete="off"
          data-branch-pattern
        />
        <el-button
          size="small"
          plain
          :disabled="busy"
          :title="t('policies.branchDecisionLabel')"
          data-branch-decision
          @click="cycleDecision(rule)"
        >
          <el-tag
            :type="DECISION_TONES[rule.decision]"
            size="small"
            effect="light"
            round
            disable-transitions
          >
            {{ DECISION_LABELS[rule.decision]() }}
          </el-tag>
        </el-button>
        <el-button
          size="small"
          text
          type="danger"
          :disabled="busy"
          data-branch-remove
          @click="removeRule(index)"
        >
          {{ t("policies.removeRule") }}
        </el-button>
      </li>
    </ul>

    <div class="flex flex-wrap items-center gap-2">
      <el-button
        size="small"
        :disabled="busy"
        data-branch-add
        @click="addRule"
      >
        {{ t("policies.addRule") }}
      </el-button>
      <el-button
        size="small"
        type="primary"
        :disabled="busy || !dirty"
        data-branch-save
        @click="submit"
      >
        {{ t("policies.saveRules") }}
      </el-button>
    </div>
  </div>
</template>
