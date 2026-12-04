<script setup lang="ts">
import { computed, inject, type Ref } from "vue";
import { Handle, Position, useVueFlow } from "@vue-flow/core";
import { useI18n } from "vue-i18n";
import type { PrefabMessage } from "../../../types/session";
import { expectsReply } from "../../../utils/flowBranch";

const props = defineProps<{
  id: string;
  data: {
    stream?: number;
    function?: number;
    messageName?: string;
    sets?: { path: string; label?: string }[];
  };
}>();

const { t } = useI18n();
const { edges } = useVueFlow();
const catalog = inject<Ref<PrefabMessage[]>>("flowCatalog");

const sx = computed(() =>
  props.data.stream != null && props.data.function != null
    ? `S${props.data.stream}F${props.data.function}`
    : "S?F?",
);

const setNames = computed(() => (props.data.sets ?? []).map((s) => s.label ?? s.path).join(", "));

// keep the outlet while an edge still uses it, even if the message no longer waits
const canTimeout = computed(
  () =>
    expectsReply(props.data, catalog?.value ?? []) ||
    edges.value.some((e) => e.source === props.id && e.sourceHandle === "timeout"),
);
</script>

<template>
  <div class="fn send" :class="{ timed: canTimeout }" @dragover.prevent>
    <Handle type="target" :position="Position.Top" />
    <div class="v">{{ sx }}</div>
    <div v-if="data.messageName" class="sub">{{ data.messageName }}</div>
    <div v-if="setNames" class="sub" :title="setNames">{{ t("flow.setsNode", { names: setNames }) }}</div>
    <Handle type="source" :position="Position.Bottom" />
    <template v-if="canTimeout">
      <span class="timeout-tag" role="img" :title="t('flow.timeout')" :aria-label="t('flow.timeout')">T</span>
      <Handle id="timeout" type="source" :position="Position.Right" />
    </template>
  </div>
</template>
