<script setup lang="ts">
/**
 * Multi-way branch editor: pick a reply, pick a field in it, compare.
 * 多路分支编辑：选回复、点选字段、比较。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { BranchCase, BranchClause } from "../../types/flow";
import type { PrefabMessage } from "../../types/session";
import { sxFy } from "../../types/session";
import {
  branchCases,
  clauseField,
  fieldOptions,
  newClause,
  resultMessage,
  type FlowSource,
} from "../../utils/flowBranch";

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
const sources = computed(() => props.ancestors);

function sourceLabel(n: FlowSource): string {
  const own = `S${n.data.stream ?? "?"}F${n.data.function ?? "?"}`;
  if (n.type !== "send") return t("flow.sourceInbound", { sx: own });
  const reply = resultMessage(n, props.catalog);
  return t("flow.sourceReply", { from: own, to: reply ? sxFy(reply) : "?" });
}

const lastLabel = computed(() =>
  sources.value[0]
    ? `${t("flow.lastResult")} · ${sourceLabel(sources.value[0])}`
    : t("flow.lastResult"),
);

function options(c: BranchClause) {
  const node = c.nodeId ? sources.value.find((n) => n.id === c.nodeId) : sources.value[0];
  return node ? fieldOptions(resultMessage(node, props.catalog)) : [];
}

function pick(i: number, j: number, c: BranchClause, path: string) {
  const next: BranchClause = { ...c, field: "bodyPath", path };
  patchClause(i, j, { ...next, label: clauseField(next, sources.value, props.catalog)?.name });
}

function save(next: BranchCase[]) {
  emit("patch", { cases: next });
}

function patchCase(i: number, next: Partial<BranchCase>) {
  save(cases.value.map((c, k) => (k === i ? { ...c, ...next } : c)));
}

function patchClause(i: number, j: number, next: Partial<BranchClause>) {
  patchCase(i, {
    clauses: cases.value[i].clauses.map((c, k) => (k === j ? { ...c, ...next } : c)),
  });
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
    <el-select
      v-if="route.clauses.length > 1"
      :model-value="route.combinator"
      size="small"
      @change="(v: 'and' | 'or') => patchCase(i, { combinator: v })"
    >
      <el-option :label="t('flow.combineAll')" value="and" />
      <el-option :label="t('flow.combineAny')" value="or" />
    </el-select>

    <div v-for="(c, j) in route.clauses" :key="j" class="clause">
      <label>
        {{ t("flow.source") }}
        <el-select
          :model-value="c.nodeId ?? ''"
          size="small"
          :empty-values="[null, undefined]"
          @change="(v: string) => patchClause(i, j, { nodeId: v || undefined, path: '', label: undefined })"
        >
          <el-option :label="lastLabel" value="" />
          <el-option v-for="n in sources" :key="n.id" :label="sourceLabel(n)" :value="n.id" />
        </el-select>
      </label>
      <label>
        {{ t("flow.field") }}
        <el-select
          :model-value="c.field === 'ack' ? 'bodyPath' : c.field"
          size="small"
          @change="(v: BranchClause['field']) => patchClause(i, j, { field: v, label: undefined })"
        >
          <el-option :label="t('flow.fieldBody')" value="bodyPath" />
          <el-option label="SxFy" value="sxFy" />
          <el-option label="SML" value="sml" />
        </el-select>
      </label>
      <template v-if="c.field === 'bodyPath' || c.field === 'ack'">
        <el-tree-select
          v-if="options(c).length"
          :model-value="clauseField(c, sources, catalog)?.path"
          :data="options(c)"
          size="small"
          check-strictly
          default-expand-all
          :render-after-expand="false"
          :placeholder="t('flow.fieldFirst')"
          @change="(v: string) => pick(i, j, c, v)"
        />
        <el-input
          v-else
          :model-value="c.path ?? ''"
          size="small"
          :placeholder="t('flow.pathManual')"
          @input="(v: string) => patchClause(i, j, { field: 'bodyPath', path: v, label: undefined })"
        />
      </template>
      <div class="row">
        <el-select
          :model-value="c.op"
          size="small"
          class="op"
          :aria-label="t('flow.op')"
          @change="(v: BranchClause['op']) => patchClause(i, j, { op: v })"
        >
          <el-option label="=" value="eq" />
          <el-option label="≠" value="ne" />
          <el-option label=">" value="gt" />
          <el-option label="<" value="lt" />
          <el-option :label="t('flow.contains')" value="contains" />
        </el-select>
        <el-input
          :model-value="c.value"
          size="small"
          :aria-label="t('flow.value')"
          :placeholder="t('flow.value')"
          @input="(v: string) => patchClause(i, j, { value: v })"
        />
        <el-button
          v-if="route.clauses.length > 1"
          size="small"
          text
          type="danger"
          :aria-label="t('flow.removeClause')"
          @click="patchCase(i, { clauses: route.clauses.filter((_, k) => k !== j) })"
        >
          ×
        </el-button>
      </div>
    </div>
    <el-button
      size="small"
      text
      @click="patchCase(i, { clauses: [...route.clauses, newClause(route.clauses[0])] })"
    >
      {{ t("flow.addClause") }}
    </el-button>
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

.hd,
.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.hd {
  font-weight: 600;
}

.clause {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
  background: var(--surface-2);
}

.clause label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: var(--muted);
}

.op {
  width: 80px;
  flex-shrink: 0;
}
</style>
