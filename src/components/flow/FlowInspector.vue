<script setup lang="ts">
import { computed, inject, type Ref } from "vue";
import { useI18n } from "vue-i18n";
import type { BranchClause, FlowNodeType, SetVarOp } from "../../types/flow";
import type { PrefabMessage, Role } from "../../types/session";
import {
  expectsReply,
  fieldOptions,
  inboundPatch,
  leafFields,
  resultMessage,
  sourceLabel,
} from "../../utils/flowBranch";
import { isHostToEquip, messageLeafLabel, sortTransactions } from "../../utils/messageTree";
import FlowClauses from "./FlowClauses.vue";
import FlowFieldSets from "./FlowFieldSets.vue";
import FlowBranchEditor from "./FlowBranchEditor.vue";
import UiPanelHeader from "../../ui/UiPanelHeader.vue";
import UiField from "../../ui/UiField.vue";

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

const role = inject<Ref<Role>>("sessionRole")!;

/** The message the trigger currently points at, if it is an inbound trigger. */
const inbound = computed(() =>
  props.node && ty.value === "trigger" && props.node.data.kind === "onInbound"
    ? resultMessage(props.node, props.catalog)
    : undefined,
);

/** What this role can receive, plus whatever is already picked. */
const inboundChoices = computed(() =>
  sortTransactions(
    props.catalog.filter(
      (m) => m === inbound.value || isHostToEquip(m.direction) !== (role.value === "host"),
    ),
  ),
);

function pickInbound(id: string) {
  const m = props.catalog.find((x) => x.id === id);
  if (props.node && m) emit("patch", inboundPatch(props.node.data, m));
}

function patch(next: Record<string, unknown>) {
  if (props.node) emit("patch", { ...props.node.data, ...next });
}

function set(key: string, value: unknown) {
  if (!props.node) return;
  emit("patch", { ...props.node.data, [key]: value });
}

function setVarSourceOptions(nodeId?: string) {
  const src = nodeId
    ? props.ancestors.find((n) => n.id === nodeId)
    : props.ancestors[0];
  return src ? fieldOptions(resultMessage(src, props.catalog)) : [];
}

function onSetVarOp(op: SetVarOp) {
  if (!props.node) return;
  if (op === "copy") {
    const src = props.ancestors[0];
    const first = src ? leafFields(resultMessage(src, props.catalog))[0] : undefined;
    patch({
      op,
      nodeId: src?.id,
      fromPath: first?.value ?? ".",
    });
    return;
  }
  patch({ op });
}
</script>

<template>
  <div class="insp ui-stack">
    <template v-if="edge">
      <UiPanelHeader :title="t('flow.inspEdge')">
        <el-button size="small" text type="danger" @click="emit('removeEdge')">
          {{ t("flow.deleteEdge") }}
        </el-button>
      </UiPanelHeader>
    </template>
    <template v-else-if="node">
      <UiPanelHeader
        :title="
          ty === 'trigger'
            ? t('flow.nodeTrigger')
            : ty === 'send'
              ? t('flow.nodeSend')
              : ty === 'delay'
                ? t('flow.nodeDelay')
                : ty === 'wait'
                  ? t('flow.nodeWait')
                  : ty === 'setVar'
                    ? t('flow.nodeSetVar')
                    : t('flow.nodeBranch')
        "
      >
        <el-button size="small" text type="danger" @click="emit('remove')">
          {{ t("flow.deleteNode") }}
        </el-button>
      </UiPanelHeader>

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
          <UiField :label="t('flow.inboundMsg')">
            <el-select
              :model-value="inbound?.id"
              size="small"
              filterable
              :placeholder="
                node.data.stream != null
                  ? `S${node.data.stream}F${node.data.function}`
                  : t('flow.pickMessage')
              "
              @change="pickInbound"
            >
              <el-option
                v-for="m in inboundChoices"
                :key="m.id"
                :label="messageLeafLabel(m)"
                :value="m.id"
              />
            </el-select>
          </UiField>
          <template v-if="node.data.stream != null">
            <div class="ui-muted">{{ t("flow.inboundHint") }}</div>
            <FlowClauses
              :clauses="(node.data.clauses as BranchClause[]) ?? []"
              :combinator="node.data.combinator as 'and' | 'or' | undefined"
              :sources="[node]"
              :catalog="catalog"
              :min="0"
              @patch="patch"
            />
          </template>
        </template>
        <div
          v-if="node.data.kind && node.data.kind !== 'manual'"
          class="ui-muted"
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
          <div class="ui-muted">{{ t("flow.sendHint") }}</div>
          <div class="ui-mono">
            S{{ node.data.stream ?? "?" }}F{{ node.data.function ?? "?" }}
            <span v-if="node.data.messageName"> · {{ node.data.messageName }}</span>
          </div>
        </div>
        <div class="ui-muted">
          {{ expectsReply(node.data, catalog) ? t("flow.sendTimeoutHint") : t("flow.noReplyHint") }}
        </div>
        <FlowFieldSets
          v-if="node.data.stream != null"
          :data="node.data"
          :sources="ancestors"
          :catalog="catalog"
          @patch="patch"
        />
      </template>

      <template v-else-if="ty === 'delay'">
        <UiField :label="t('flow.delayMs')">
          <el-input-number
            :model-value="(node.data.ms as number) ?? 0"
            size="small"
            :min="0"
            :step="100"
            controls-position="right"
            @change="(v: number | undefined) => set('ms', v ?? 0)"
          />
        </UiField>
      </template>

      <template v-else-if="ty === 'wait'">
        <div class="wait-ids ui-row">
          <UiField label="Stream">
          <el-input-number
            :model-value="(node.data.stream as number) ?? 1"
            size="small"
            :min="0"
            :max="127"
            controls-position="right"
            @change="(v: number | undefined) => set('stream', v ?? 1)"
          />
        </UiField>
          <UiField label="Function">
          <el-input-number
            :model-value="(node.data.function as number) ?? 1"
            size="small"
            :min="0"
            :max="255"
            controls-position="right"
            @change="(v: number | undefined) => set('function', v ?? 1)"
          />
        </UiField>
        </div>
        <UiField :label="t('flow.timeoutMs')">
          <el-input-number
          :model-value="(node.data.timeoutMs as number) ?? 45000"
          size="small"
          :min="100"
          :step="1000"
          controls-position="right"
          @change="(v: number | undefined) => set('timeoutMs', v ?? 45000)"
        />
        </UiField>
      </template>

      <template v-else-if="ty === 'setVar'">
        <UiField :label="t('flow.varName')">
          <el-input
            :model-value="(node.data.name as string) ?? ''"
            size="small"
            :placeholder="t('flow.varNamePh')"
            @input="(v: string) => set('name', v)"
          />
        </UiField>
        <UiField :label="t('flow.varOp')">
          <el-select
            :model-value="(node.data.op as SetVarOp) ?? 'set'"
            size="small"
            @change="onSetVarOp"
          >
            <el-option :label="t('flow.varOpSet')" value="set" />
            <el-option :label="t('flow.varOpInc')" value="inc" />
            <el-option :label="t('flow.varOpDec')" value="dec" />
            <el-option :label="t('flow.varOpCopy')" value="copy" />
          </el-select>
        </UiField>
        <template v-if="node.data.op === 'copy'">
          <UiField :label="t('flow.source')">
            <el-select
              :model-value="(node.data.nodeId as string) ?? ''"
              size="small"
              :empty-values="[null, undefined]"
              @change="(v: string) => patch({ nodeId: v || undefined, fromPath: '' })"
            >
              <el-option :label="t('flow.lastResult')" value="" />
              <el-option
                v-for="n in ancestors"
                :key="n.id"
                :label="sourceLabel(n, catalog, t)"
                :value="n.id"
              />
            </el-select>
          </UiField>
          <el-tree-select
            v-if="setVarSourceOptions(node.data.nodeId as string | undefined).length"
            :model-value="(node.data.fromPath as string) ?? ''"
            :data="setVarSourceOptions(node.data.nodeId as string | undefined)"
            size="small"
            check-strictly
            default-expand-all
            :render-after-expand="false"
            :placeholder="t('flow.fieldFirst')"
            @change="(v: string) => set('fromPath', v)"
          />
          <el-input
            v-else
            :model-value="(node.data.fromPath as string) ?? ''"
            size="small"
            :placeholder="t('flow.pathManual')"
            @input="(v: string) => set('fromPath', v)"
          />
        </template>
        <UiField v-else :label="t('flow.value')">
          <el-input
            :model-value="(node.data.value as string) ?? ''"
            size="small"
            :placeholder="t('flow.varValuePh')"
            @input="(v: string) => set('value', v)"
          />
        </UiField>
        <div class="ui-muted">{{ t("flow.varHint") }}</div>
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
    <div v-else class="ui-muted">{{ t("flow.inspHint") }}</div>
  </div>
</template>

<style scoped>
.insp {
  min-height: 0;
  overflow: auto;
  padding: var(--space-3);
  font-size: var(--text-sm);
}

.wait-ids > * {
  flex: 1;
}

.send-drop {
  min-height: 72px;
  padding: var(--space-2);
  border: 1px dashed var(--border);
  background: var(--surface-2);
}
</style>
