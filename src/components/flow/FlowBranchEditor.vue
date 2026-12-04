<script setup lang="ts">
/**
 * Multi-way branch editor: pick a reply, pick a field in it, compare.
 * 多路分支编辑：选回复、点选字段、比较。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { BranchCase } from "../../types/flow";
import type { PrefabMessage } from "../../types/session";
import { branchCases, newClause, type FlowSource } from "../../utils/flowBranch";
import FlowClauses from "./FlowClauses.vue";

const props = defineProps<{
  data: Record<string, unknown>;
  /** Upstream nodes that yield a message, nearest first. */
  ancestors: FlowSource[];
  catalog: PrefabMessage[];
}>();

const emit = defineEmits<{
  patch: [data: Record<string, unknown>];
  removeOutlet: [handle: string];
}>();

const { t } = useI18n();

const cases = computed(() => branchCases(props.data));

function save(next: BranchCase[]) {
  emit("patch", { cases: next });
}

function patchCase(i: number, next: Partial<BranchCase>) {
  save(cases.value.map((c, k) => (k === i ? { ...c, ...next } : c)));
}

function addCase() {
  // copy the previous route's subject so only the value usually needs changing
  const previous = cases.value[cases.value.length - 1];
  save([
    ...cases.value,
    {
      id: `case-${crypto.randomUUID().slice(0, 8)}`,
      combinator: "and",
      clauses: [newClause(previous?.clauses[0])],
    },
  ]);
}

function removeCase(i: number) {
  emit("removeOutlet", cases.value[i].id);
  save(cases.value.filter((_, k) => k !== i));
}
</script>

<template>
  <div class="hint">{{ t("flow.elseHint") }}</div>

  <div v-for="(route, i) in cases" :key="route.id" class="route">
    <div class="hd">
      <span>{{ t("flow.caseN", { n: i + 1 }) }}</span>
      <el-button v-if="cases.length > 1" size="small" text type="danger" @click="removeCase(i)">
        {{ t("flow.removeCase") }}
      </el-button>
    </div>
    <FlowClauses
      :clauses="route.clauses"
      :combinator="route.combinator"
      :sources="ancestors"
      :catalog="catalog"
      :min="1"
      pick-source
      @patch="(next) => patchCase(i, next)"
    />
  </div>

  <el-button size="small" @click="addCase">{{ t("flow.addCase") }}</el-button>
</template>

<style scoped>
.hint {
  color: var(--muted);
}

.route {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
  border: 1px solid var(--border);
}

.hd {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  font-weight: 600;
}
</style>
