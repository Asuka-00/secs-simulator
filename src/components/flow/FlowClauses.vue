<script setup lang="ts">
/**
 * Condition rows (field, operator, value), shared by branch routes and the inbound trigger.
 * 条件行（字段、比较、值），分支与入站触发共用。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { BranchCase, BranchClause } from "../../types/flow";
import type { PrefabMessage } from "../../types/session";
import { sxFy } from "../../types/session";
import {
  clauseField,
  fieldOptions,
  newClause,
  resultMessage,
  type FlowSource,
} from "../../utils/flowBranch";

const props = defineProps<{
  clauses: BranchClause[];
  combinator?: BranchCase["combinator"];
  /** Nodes whose message can be checked, nearest first. */
  sources: FlowSource[];
  catalog: PrefabMessage[];
  /** The trigger only ever checks the message that arrived. */
  pickSource?: boolean;
  /** Rows that cannot be removed. */
  min: number;
}>();

const emit = defineEmits<{
  patch: [next: { clauses?: BranchClause[]; combinator?: BranchCase["combinator"] }];
}>();

const { t } = useI18n();

function sourceLabel(n: FlowSource): string {
  const own = `S${n.data.stream ?? "?"}F${n.data.function ?? "?"}`;
  if (n.type !== "send") return t("flow.sourceInbound", { sx: own });
  const reply = resultMessage(n, props.catalog);
  return t("flow.sourceReply", { from: own, to: reply ? sxFy(reply) : "?" });
}

const lastLabel = computed(() =>
  props.sources[0]
    ? `${t("flow.lastResult")} · ${sourceLabel(props.sources[0])}`
    : t("flow.lastResult"),
);

function options(c: BranchClause) {
  const node = c.nodeId ? props.sources.find((n) => n.id === c.nodeId) : props.sources[0];
  return node ? fieldOptions(resultMessage(node, props.catalog)) : [];
}

function pick(j: number, c: BranchClause, path: string) {
  const next: BranchClause = { ...c, field: "bodyPath", path };
  patchClause(j, { ...next, label: clauseField(next, props.sources, props.catalog)?.name });
}

function patchClause(j: number, next: Partial<BranchClause>) {
  emit("patch", { clauses: props.clauses.map((c, k) => (k === j ? { ...c, ...next } : c)) });
}
</script>

<template>
  <el-select
    v-if="clauses.length > 1"
    :model-value="combinator ?? 'and'"
    size="small"
    @change="(v: 'and' | 'or') => emit('patch', { combinator: v })"
  >
    <el-option :label="t('flow.combineAll')" value="and" />
    <el-option :label="t('flow.combineAny')" value="or" />
  </el-select>

  <div v-for="(c, j) in clauses" :key="j" class="clause">
    <label v-if="pickSource">
      {{ t("flow.source") }}
      <el-select
        :model-value="c.nodeId ?? ''"
        size="small"
        :empty-values="[null, undefined]"
        @change="(v: string) => patchClause(j, { nodeId: v || undefined, path: '', label: undefined })"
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
        @change="(v: BranchClause['field']) => patchClause(j, { field: v, label: undefined })"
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
        @change="(v: string) => pick(j, c, v)"
      />
      <el-input
        v-else
        :model-value="c.path ?? ''"
        size="small"
        :placeholder="t('flow.pathManual')"
        @input="(v: string) => patchClause(j, { field: 'bodyPath', path: v, label: undefined })"
      />
    </template>
    <div class="row">
      <el-select
        :model-value="c.op"
        size="small"
        class="op"
        :aria-label="t('flow.op')"
        @change="(v: BranchClause['op']) => patchClause(j, { op: v })"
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
        @input="(v: string) => patchClause(j, { value: v })"
      />
      <el-button
        v-if="clauses.length > min"
        size="small"
        text
        type="danger"
        :aria-label="t('flow.removeClause')"
        @click="emit('patch', { clauses: clauses.filter((_, k) => k !== j) })"
      >
        ×
      </el-button>
    </div>
  </div>
  <el-button
    size="small"
    text
    @click="emit('patch', { clauses: [...clauses, newClause(clauses[0])] })"
  >
    {{ t("flow.addClause") }}
  </el-button>
</template>

<style scoped>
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

.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.op {
  width: 80px;
  flex-shrink: 0;
}
</style>
