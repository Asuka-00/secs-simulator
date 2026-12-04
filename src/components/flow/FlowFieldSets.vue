<script setup lang="ts">
/**
 * Values a send node puts into its message: fixed, the current time, or copied from a received one.
 * 发送节点的字段赋值：固定值、当前时间，或取自收到的消息。
 */
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FieldSet } from "../../types/flow";
import type { PrefabMessage } from "../../types/session";
import {
  fieldOptions,
  leafFields,
  primaryOf,
  resultMessage,
  sourceLabel,
  type FlowSource,
} from "../../utils/flowBranch";

const props = defineProps<{
  data: Record<string, unknown>;
  /** Upstream nodes that yield a message, nearest first. */
  sources: FlowSource[];
  catalog: PrefabMessage[];
}>();

const emit = defineEmits<{
  patch: [next: { sets: FieldSet[] }];
}>();

const { t } = useI18n();

const sets = computed(() => (props.data.sets as FieldSet[] | undefined) ?? []);
const target = computed(() => primaryOf(props.data, props.catalog));
const targets = computed(() => leafFields(target.value));
const unused = computed(() => targets.value.find((o) => !sets.value.some((s) => s.path === o.value)));

function received(nodeId: string): PrefabMessage | undefined {
  const node = props.sources.find((n) => n.id === nodeId);
  return node && resultMessage(node, props.catalog);
}

function patchSet(i: number, next: Partial<FieldSet>) {
  emit("patch", { sets: sets.value.map((s, k) => (k === i ? { ...s, ...next } : s)) });
}

function pickTarget(i: number, path: string) {
  patchSet(i, { path, label: targets.value.find((o) => o.value === path)?.name });
}

const NOW = "@now";

/** "" is a fixed value, NOW the time; a node id copies, preferring the field of the same name. */
function pickSource(i: number, nodeId: string) {
  if (!nodeId || nodeId === NOW) {
    return patchSet(i, { now: nodeId === NOW || undefined, nodeId: undefined, fromPath: undefined });
  }
  const fields = leafFields(received(nodeId));
  const match = fields.find((o) => o.name === sets.value[i].label) ?? fields[0];
  patchSet(i, { now: undefined, nodeId, fromPath: match?.value, value: "" });
}

function add() {
  const field = unused.value;
  if (field) emit("patch", { sets: [...sets.value, { path: field.value, label: field.name, value: "" }] });
}
</script>

<template>
  <div class="hd">{{ t("flow.sets") }}</div>
  <div class="hint">{{ targets.length ? t("flow.setsHint") : t("flow.noFields") }}</div>

  <div v-for="(s, i) in sets" :key="i" class="set">
    <div class="row">
      <el-tree-select
        :model-value="s.path"
        :data="fieldOptions(target)"
        size="small"
        check-strictly
        default-expand-all
        :render-after-expand="false"
        :aria-label="t('flow.field')"
        @change="(v: string) => pickTarget(i, v)"
      />
      <el-button
        size="small"
        text
        type="danger"
        :aria-label="t('flow.removeSet')"
        @click="emit('patch', { sets: sets.filter((_, k) => k !== i) })"
      >
        ×
      </el-button>
    </div>
    <el-select
      :model-value="s.now ? NOW : (s.nodeId ?? '')"
      size="small"
      :empty-values="[null, undefined]"
      :aria-label="t('flow.valueFrom')"
      @change="(v: string) => pickSource(i, v)"
    >
      <el-option :label="t('flow.setFixed')" value="" />
      <el-option :label="t('flow.setNow')" :value="NOW" />
      <el-option
        v-for="n in sources"
        :key="n.id"
        :label="t('flow.setFrom', { from: sourceLabel(n, catalog, t) })"
        :value="n.id"
      />
      <el-option
        v-if="s.nodeId && !sources.some((n) => n.id === s.nodeId)"
        :label="t('flow.missingSource')"
        :value="s.nodeId"
        disabled
      />
    </el-select>
    <el-tree-select
      v-if="s.nodeId"
      :model-value="s.fromPath"
      :data="fieldOptions(received(s.nodeId))"
      size="small"
      check-strictly
      default-expand-all
      :render-after-expand="false"
      :aria-label="t('flow.field')"
      @change="(v: string) => patchSet(i, { fromPath: v })"
    />
    <div v-else-if="s.now" class="hint">{{ t("flow.nowHint") }}</div>
    <el-input
      v-else
      :model-value="s.value"
      size="small"
      :aria-label="t('flow.value')"
      :placeholder="t('flow.value')"
      @input="(v: string) => patchSet(i, { value: v })"
    />
  </div>

  <el-button v-if="targets.length" size="small" :disabled="!unused" @click="add">
    {{ t("flow.addSet") }}
  </el-button>
</template>

<style scoped>
.hd {
  font-weight: 600;
}

.hint {
  color: var(--muted);
}

.set {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 8px;
  background: var(--surface-2);
}

.row {
  display: flex;
  align-items: center;
  gap: 8px;
}
</style>
