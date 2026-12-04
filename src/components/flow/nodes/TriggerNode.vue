<script setup lang="ts">
import { computed, inject, type Ref } from "vue";
import { Handle, Position } from "@vue-flow/core";
import { useI18n } from "vue-i18n";
import type { BranchClause } from "../../../types/flow";
import type { PrefabMessage } from "../../../types/session";
import { describeClause } from "../../../utils/flowBranch";

const props = defineProps<{
  id: string;
  data: {
    messageId?: string;
    messageName?: string;
    clauses?: BranchClause[];
    kind?: string;
    stream?: number;
    function?: number;
    intervalMs?: number;
  };
}>();

const { t } = useI18n();
const catalog = inject<Ref<PrefabMessage[]>>("flowCatalog");

const condition = computed(() => {
  const [first, ...rest] = (props.data.kind === "onInbound" && props.data.clauses) || [];
  if (!first) return "";
  const self = { id: props.id, type: "trigger", data: props.data };
  const text = describeClause(first, [self], catalog?.value ?? [], t("flow.fieldFirst"));
  return rest.length ? `${text} …` : text;
});

const label = computed(() => {
  switch (props.data.kind) {
    case "onSelected":
      return t("flow.kindSelected");
    case "onInbound":
      return `S${props.data.stream ?? "?"}F${props.data.function ?? "?"}`;
    case "interval":
      return `${props.data.intervalMs ?? 5000} ms`;
    default:
      return t("flow.kindManual");
  }
});
</script>

<template>
  <div class="fn trigger">
    <div class="k">{{ t("flow.nodeTrigger") }}</div>
    <div class="v">{{ label }}</div>
    <div v-if="condition" class="v" :title="condition">{{ condition }}</div>
    <Handle type="source" :position="Position.Bottom" />
  </div>
</template>
