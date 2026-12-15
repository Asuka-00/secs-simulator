<script setup lang="ts">
import { computed } from "vue";
import { Handle, Position } from "@vue-flow/core";
import { useI18n } from "vue-i18n";
import type { SetVarOp } from "../../../types/flow";

const props = defineProps<{
  data: { name?: string; op?: SetVarOp; value?: string; fromPath?: string };
}>();
const { t } = useI18n();

const summary = computed(() => {
  const name = props.data.name?.trim() || "?";
  const op = props.data.op ?? "set";
  if (op === "inc") return `${name} += ${props.data.value || "1"}`;
  if (op === "dec") return `${name} -= ${props.data.value || "1"}`;
  if (op === "copy") return `${name} ← ${props.data.fromPath || "."}`;
  return `${name} = ${props.data.value ?? ""}`;
});
</script>

<template>
  <div class="fn setvar">
    <Handle type="target" :position="Position.Top" />
    <div class="k">{{ t("flow.nodeSetVar") }}</div>
    <div class="v ui-mono ui-ellipsis" :title="summary">{{ summary }}</div>
    <Handle type="source" :position="Position.Bottom" />
  </div>
</template>
