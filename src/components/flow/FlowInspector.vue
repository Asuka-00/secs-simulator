<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FlowNodeType } from "../../types/flow";
import type { PrefabMessage } from "../../types/session";
import { expectsReply } from "../../utils/flowBranch";
import FlowBranchEditor from "./FlowBranchEditor.vue";

interface InspNode {
  id: string;
  type?: string;
  data: Record<string, unknown>;
}

interface InspEdge {
  id: string;
  source: string;
  target: string;
}

const props = defineProps<{
  node: InspNode | null;
  edge?: InspEdge | null;
  ancestors: InspNode[];
  catalog: PrefabMessage[];
}>();

const emit = defineEmits<{
  patch: [data: Record<string, unknown>];
  remove: [];
  removeEdge: [];
  removeOutlet: [handle: string];
}>();

const { t } = useI18n();

const ty = computed(() => (props.node?.type ?? "") as FlowNodeType | "");

function set(key: string, value: unknown) {
  if (!props.node) return;
  emit("patch", { ...props.node.data, [key]: value });
}
</script>

<template>
  <div class="insp">
    <template v-if="edge">
      <div class="hd">
        <span>{{ t("flow.inspEdge") }}</span>
        <el-button size="small" text type="danger" @click="emit('removeEdge')">
          {{ t("flow.deleteEdge") }}
        </el-button>
      </div>
    </template>
    <template v-else-if="node">
      <div class="hd">
        <span>{{
          ty === "trigger"
            ? t("flow.nodeTrigger")
            : ty === "send"
              ? t("flow.nodeSend")
              : ty === "delay"
                ? t("flow.nodeDelay")
                : ty === "wait"
                  ? t("flow.nodeWait")
                  : t("flow.nodeBranch")
        }}</span>
        <el-button size="small" text type="danger" @click="emit('remove')">
          {{ t("flow.deleteNode") }}
        </el-button>
      </div>

      <template v-if="ty === 'trigger'">
        <el-select
          :model-value="node.data.kind ?? 'manual'"
          size="small"
          @change="(v: string) => set('kind', v)"
        >
          <el-option :label="t('flow.kindManual')" value="manual" />
          <el-option :label="t('flow.kindSelected')" value="onSelected" />
          <el-option :label="t('flow.kindInbound')" value="onInbound" />
          <el-option :label="t('flow.kindInterval')" value="interval" />
        </el-select>
        <template v-if="node.data.kind === 'onInbound'">
          <div class="row">
            <el-input-number
              :model-value="(node.data.stream as number) ?? 1"
              size="small"
              :min="0"
              :max="127"
              controls-position="right"
              @change="(v: number | undefined) => set('stream', v ?? 1)"
            />
            <el-input-number
              :model-value="(node.data.function as number) ?? 1"
              size="small"
              :min="0"
              :max="255"
              controls-position="right"
              @change="(v: number | undefined) => set('function', v ?? 1)"
            />
          </div>
        </template>
        <div
          v-if="node.data.kind && node.data.kind !== 'manual'"
          class="hint"
        >
          {{ t("flow.triggerAutoHint") }}
        </div>
        <el-input-number
          v-if="node.data.kind === 'interval'"
          :model-value="(node.data.intervalMs as number) ?? 5000"
          size="small"
          :min="200"
          :step="500"
          controls-position="right"
          @change="(v: number | undefined) => set('intervalMs', v ?? 5000)"
        />
      </template>

      <template v-else-if="ty === 'send'">
        <div class="send-drop">
          <div class="hint">{{ t("flow.sendHint") }}</div>
          <div class="mono">
            S{{ node.data.stream ?? "?" }}F{{ node.data.function ?? "?" }}
            <span v-if="node.data.messageName"> · {{ node.data.messageName }}</span>
          </div>
        </div>
        <div class="hint">
          {{ expectsReply(node.data, catalog) ? t("flow.sendTimeoutHint") : t("flow.noReplyHint") }}
        </div>
      </template>

      <template v-else-if="ty === 'delay'">
        <el-input-number
          :model-value="(node.data.ms as number) ?? 0"
          size="small"
          :min="0"
          :step="100"
          controls-position="right"
          @change="(v: number | undefined) => set('ms', v ?? 0)"
        />
      </template>

      <template v-else-if="ty === 'wait'">
        <div class="row">
          <label class="field">
          {{ "Stream" }}
          <el-input-number
            :model-value="(node.data.stream as number) ?? 1"
            size="small"
            :min="0"
            :max="127"
            controls-position="right"
            @change="(v: number | undefined) => set('stream', v ?? 1)"
          />
        </label>
          <label class="field">
          {{ "Function" }}
          <el-input-number
            :model-value="(node.data.function as number) ?? 1"
            size="small"
            :min="0"
            :max="255"
            controls-position="right"
            @change="(v: number | undefined) => set('function', v ?? 1)"
          />
        </label>
        </div>
        <label class="field">
          {{ t("flow.timeoutMs") }}
          <el-input-number
          :model-value="(node.data.timeoutMs as number) ?? 45000"
          size="small"
          :min="100"
          :step="1000"
          controls-position="right"
          @change="(v: number | undefined) => set('timeoutMs', v ?? 45000)"
        />
        </label>
      </template>

      <FlowBranchEditor
        v-else-if="ty === 'branch'"
        :data="node.data"
        :ancestors="ancestors"
        :catalog="catalog"
        @patch="(d) => emit('patch', d)"
        @remove-outlet="(h) => emit('removeOutlet', h)"
      />
    </template>
    <div v-else class="empty">{{ t("flow.inspHint") }}</div>
  </div>
</template>

<style scoped>
.insp {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px;
  font-size: 12px;
  min-height: 0;
  overflow: auto;
}

.hd {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-weight: 600;
}

.empty,
.hint,
.sub {
  color: var(--muted);
  font-size: 12px;
}

.row {
  display: flex;
  gap: 6px;
}

.field {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 4px;
  color: var(--muted);
}

.field .el-input-number {
  width: 100%;
}

.mono {
  font-family: var(--font-mono);
}

.send-drop {
  min-height: 72px;
  padding: 8px;
  border: 1px dashed var(--border);
  background: var(--surface-2);
}
</style>
