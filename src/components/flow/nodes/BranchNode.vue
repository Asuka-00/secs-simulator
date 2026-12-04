<script setup lang="ts">
import { computed, inject, nextTick, watch, type Ref } from "vue";
import { Handle, Position, useVueFlow } from "@vue-flow/core";
import { useI18n } from "vue-i18n";
import type { BranchClause } from "../../../types/flow";
import type { PrefabMessage } from "../../../types/session";
import { branchCases, branchSources, clauseField } from "../../../utils/flowBranch";

const props = defineProps<{ id: string; data: Record<string, unknown> }>();
const { t } = useI18n();
const { nodes, edges, updateNodeInternals } = useVueFlow();
const catalog = inject<Ref<PrefabMessage[]>>("flowCatalog");
const sources = computed(() =>
  branchSources(props.id, nodes.value, edges.value, catalog?.value ?? []),
);

const OPS = { eq: "=", ne: "≠", gt: ">", lt: "<", contains: "∋" } as const;

function describe(c: BranchClause): string {
  const field =
    c.field === "sxFy" || c.field === "sml"
      ? c.field
      : (clauseField(c, sources.value, catalog?.value ?? [])?.name ??
        ((c.field === "bodyPath" && c.path) || t("flow.fieldFirst")));
  return `${field} ${OPS[c.op]} ${c.value}`;
}

const outlets = computed(() => [
  ...branchCases(props.data).map((r) => ({
    id: r.id,
    text: r.clauses.length
      ? describe(r.clauses[0]) + (r.clauses.length > 1 ? " …" : "")
      : t("flow.branchEmpty"),
  })),
  { id: "else", text: t("flow.else") },
]);

// handles move when routes change; Vue Flow must re-measure them
watch(
  () => outlets.value.length,
  () => nextTick(() => updateNodeInternals([props.id])),
);
</script>

<template>
  <div class="fn branch" :style="{ minWidth: `${outlets.length * 96}px` }">
    <Handle type="target" :position="Position.Top" />
    <div class="k">{{ t("flow.nodeBranch") }}</div>
    <div class="handles">
      <span v-for="o in outlets" :key="o.id" :title="o.text">{{ o.text }}</span>
    </div>
    <Handle
      v-for="(o, i) in outlets"
      :id="o.id"
      :key="o.id"
      type="source"
      :position="Position.Bottom"
      :style="{ left: `${((i + 0.5) / outlets.length) * 100}%` }"
    />
  </div>
</template>
