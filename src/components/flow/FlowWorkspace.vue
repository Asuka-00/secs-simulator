<script setup lang="ts">
import { computed, markRaw, nextTick, onBeforeUnmount, onMounted, provide, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { invoke } from "@tauri-apps/api/core";
import { VueFlow, useVueFlow, type Connection } from "@vue-flow/core";
import { Background } from "@vue-flow/background";
import { Controls } from "@vue-flow/controls";
import "@vue-flow/core/dist/style.css";
import "@vue-flow/core/dist/theme-default.css";
import "@vue-flow/controls/dist/style.css";
import type { FlowDef, FlowNodeType } from "../../types/flow";
import { FLOW_DND } from "../../types/flow";
import type { LogEntry, PrefabMessage } from "../../types/session";
import MessageLog from "../MessageLog.vue";
import { useSessionStore } from "../../stores/session";
import { sxFy } from "../../types/session";
import { directionText } from "../../utils/messageTree";
import DirectionMark from "../DirectionMark.vue";
import { blankFlow, buildPreset, type PresetKind } from "./presets";
import FlowInspector from "./FlowInspector.vue";
import SessionVarsDialog from "../SessionVarsDialog.vue";
import {
  branchCases,
  branchSources,
  cloneFlow,
  inboundPatch,
  labelFirstValues,
  newClause,
} from "../../utils/flowBranch";
import TriggerNode from "./nodes/TriggerNode.vue";
import SendNode from "./nodes/SendNode.vue";
import DelayNode from "./nodes/DelayNode.vue";
import WaitNode from "./nodes/WaitNode.vue";
import BranchNode from "./nodes/BranchNode.vue";
import SetVarNode from "./nodes/SetVarNode.vue";

const props = defineProps<{
  sessionId: string;
  catalog: PrefabMessage[];
  canRun: boolean;
  logs: LogEntry[];
}>();

const emit = defineEmits<{
  persist: [];
  clearLogs: [];
  exportLogs: [format: "text" | "json"];
  resendSml: [sml: string];
  saveToLibrary: [entry: LogEntry];
}>();
provide("flowCatalog", computed(() => props.catalog));
const { t } = useI18n();
const store = useSessionStore();
const varsOpen = ref(false);

const nodeTypes = {
  trigger: markRaw(TriggerNode),
  send: markRaw(SendNode),
  delay: markRaw(DelayNode),
  wait: markRaw(WaitNode),
  branch: markRaw(BranchNode),
  setVar: markRaw(SetVarNode),
} as any;

const flows = ref<FlowDef[]>([]);
const activeId = ref<string | null>(null);
const nodes = ref<any[]>([]);
const edges = ref<any[]>([]);
const filter = ref("");
const saving = ref(false);
const draggingSend = ref(false);
let saveTimer: ReturnType<typeof setTimeout> | null = null;
let skipWatch = false;

type DropPayload = {
  kind: string;
  type?: FlowNodeType;
  messageId?: string;
  stream?: number;
  function?: number;
  direction?: string;
  messageName?: string;
};
let dragPayload: DropPayload | null = null;

const flowCanvasId = computed(() => `flow-${props.sessionId}`);
const { screenToFlowCoordinate, addEdges, onConnect, removeEdges } = useVueFlow({
  id: `flow-${props.sessionId}`,
});

function isDefaultOutlet(handle: string | null | undefined): boolean {
  return handle == null || handle === "" || handle === "source";
}

function sameSourceOutlet(
  a: { source: string; sourceHandle?: string | null },
  b: { source: string; sourceHandle?: string | null },
): boolean {
  if (a.source !== b.source) return false;
  const ah = a.sourceHandle ?? null;
  const bh = b.sourceHandle ?? null;
  if (ah === bh) return true;
  return isDefaultOutlet(ah) && isDefaultOutlet(bh);
}

onConnect((c: Connection) => {
  const stale = edges.value.filter((e) => sameSourceOutlet(e, c)).map((e) => e.id);
  if (stale.length) removeEdges(stale);
  addEdges(c);
});

const active = computed(() => flows.value.find((f) => f.id === activeId.value) ?? null);
const selectedEdge = computed(() => edges.value.find((e) => e.selected) ?? null);
const selected = computed(() =>
  selectedEdge.value ? null : (nodes.value.find((n) => n.selected) ?? null),
);
const isRunning = computed(
  () =>
    !!activeId.value && store.isFlowRunning(props.sessionId, activeId.value),
);

function mapErr(e: unknown): string {
  const s = String(e);
  if (s.includes("flow already running")) return t("flow.errRunning");
  if (s.includes("session is not open") || s.includes("session closed")) {
    return t("flow.errNotOpen");
  }
  if (s.includes("flow not found")) return t("flow.errNotFound");
  return s;
}

const ancestors = computed(() =>
  selected.value?.type === "branch" ||
  selected.value?.type === "send" ||
  selected.value?.type === "setVar"
    ? branchSources(selected.value.id, nodes.value, edges.value, props.catalog)
    : [],
);

const paletteTypes = computed(() => [
  { type: "trigger" as const, label: t("flow.nodeTrigger") },
  { type: "send" as const, label: t("flow.nodeSend") },
  { type: "wait" as const, label: t("flow.nodeWait") },
  { type: "delay" as const, label: t("flow.nodeDelay") },
  { type: "branch" as const, label: t("flow.nodeBranch") },
  { type: "setVar" as const, label: t("flow.nodeSetVar") },
]);

const paletteMsgs = computed(() => {
  const q = filter.value.trim().toLowerCase();
  return props.catalog.filter((m) => {
    if (!q) return true;
    return (
      sxFy(m).toLowerCase().includes(q) ||
      (m.messageName || "").toLowerCase().includes(q) ||
      (m.description || "").toLowerCase().includes(q) ||
      directionText(m.direction).toLowerCase().includes(q)
    );
  });
});

function toPersist(): FlowDef[] {
  return flows.value.map((f) =>
    f.id !== activeId.value
      ? f
      : {
          ...f,
          nodes: nodes.value.map((n) => ({
            id: n.id,
            type: (n.type ?? "send") as FlowNodeType,
            position: n.position,
            data:
              n.type === "branch"
                ? labelFirstValues(
                    n.data,
                    branchSources(n.id, nodes.value, edges.value, props.catalog),
                    props.catalog,
                  )
                : n.type === "trigger" && n.data.clauses?.length
                  ? labelFirstValues(n.data, [{ ...n }], props.catalog)
                  : { ...(n.data as Record<string, unknown>) },
          })),
          edges: edges.value.map((e) => ({
            id: e.id,
            source: e.source,
            target: e.target,
            sourceHandle: e.sourceHandle,
            targetHandle: e.targetHandle,
          })),
        },
  );
}

/** Plain copy of what is on the canvas, without Vue Flow internals. */
function graph() {
  return {
    nodes: nodes.value.map(({ id, type, position, data }) => ({ id, type, position: { ...position }, data })),
    edges: edges.value.map(({ id, source, target, sourceHandle, targetHandle }) => ({
      id,
      source,
      target,
      sourceHandle,
      targetHandle,
    })),
  };
}

// Undo only brings deleted nodes and edges back; later edits are left alone.
const undoStack = ref<ReturnType<typeof graph>[]>([]);
let known: ReturnType<typeof graph> = { nodes: [], edges: [] };
let removedAt = 0;

function recordRemovals(next: ReturnType<typeof graph>) {
  const kept = new Set([...next.nodes, ...next.edges].map((x) => x.id));
  const removed = {
    nodes: known.nodes.filter((n) => !kept.has(n.id)),
    // an edge replaced on the same outlet was rewired, not deleted
    edges: known.edges.filter((e) => !kept.has(e.id) && !next.edges.some((o) => sameSourceOutlet(o, e))),
  };
  if (!removed.nodes.length && !removed.edges.length) return;
  // one delete key press arrives as two changes (edges, then the node): keep them one step
  const last = Date.now() - removedAt < 100 ? undoStack.value[undoStack.value.length - 1] : undefined;
  removedAt = Date.now();
  if (last) {
    removed.nodes.push(...last.nodes);
    removed.edges.push(...last.edges);
  }
  undoStack.value = [...undoStack.value.slice(last ? -50 : -49, last ? -1 : undefined), removed];
}

async function undoRemove() {
  const entry = undoStack.value[undoStack.value.length - 1];
  if (!entry) return;
  undoStack.value = undoStack.value.slice(0, -1);
  const have = new Set(nodes.value.map((n) => n.id));
  nodes.value = [
    ...nodes.value.map((n) => ({ ...n, selected: false })),
    ...entry.nodes.filter((n) => !have.has(n.id)),
  ];
  await nextTick(); // Vue Flow drops an edge whose nodes it does not know yet
  const outletExists = (e: (typeof entry.edges)[number]) => {
    const source = nodes.value.find((n) => n.id === e.source);
    if (!source || !nodes.value.some((n) => n.id === e.target)) return false;
    if (source.type !== "branch" || e.sourceHandle === "else") return true;
    return branchCases(source.data).some((r) => r.id === e.sourceHandle);
  };
  edges.value = [
    ...edges.value,
    ...entry.edges
      .filter((e) => outletExists(e) && !edges.value.some((o) => o.id === e.id || sameSourceOutlet(o, e)))
      .map((e) => ({ ...e, selectable: true, deletable: true })),
  ];
}

function onKeydown(ev: KeyboardEvent) {
  if (!(ev.metaKey || ev.ctrlKey) || ev.shiftKey || ev.key.toLowerCase() !== "z") return;
  if ((ev.target as HTMLElement | null)?.closest("input, textarea, [contenteditable]")) return;
  ev.preventDefault();
  void undoRemove();
}

const failure = computed(() => store.flowFailures[`${props.sessionId}:${activeId.value}`]);
const failedNode = computed(() => {
  const n = nodes.value.find((x) => x.id === failure.value?.nodeId);
  if (!n) return "";
  const label = paletteTypes.value.find((p) => p.type === n.type)?.label ?? "";
  return n.data.stream != null ? `${label} S${n.data.stream}F${n.data.function}` : label;
});

function dismissFailure() {
  delete store.flowFailures[`${props.sessionId}:${activeId.value}`];
}

/** Run state on the nodes; a failed node keeps its mark after the run ends. */
function paint(nodeId?: string, status?: string) {
  nodes.value = nodes.value.map((n) => ({
    ...n,
    class: n.id === nodeId ? `is-${status}` : n.id === failure.value?.nodeId ? "is-failed" : "",
  }));
}

watch(failure, () => paint());

function applyFlow(f: FlowDef | null) {
  skipWatch = true;
  undoStack.value = [];
  const failed = f && store.flowFailures[`${props.sessionId}:${f.id}`]?.nodeId;
  if (!f) {
    nodes.value = [];
    edges.value = [];
  } else {
    nodes.value = f.nodes.map((n) => ({ ...n, class: n.id === failed ? "is-failed" : "" }));
    edges.value = f.edges.map((e) => ({
      ...e,
      selectable: true,
      deletable: true,
    }));
  }
  known = graph();
  nextTick(() => {
    skipWatch = false;
  });
}

function scheduleSave() {
  if (skipWatch) return;
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = null;
    void flushSave();
  }, 400);
}

async function flushSave() {
  saving.value = true;
  try {
    const next = toPersist();
    flows.value = next;
    await invoke("session_set_flows", { id: props.sessionId, flows: next });
    emit("persist");
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

watch(
  [nodes, edges],
  () => {
    const next = graph();
    if (!skipWatch) recordRemovals(next);
    known = next;
    scheduleSave();
  },
  { deep: true },
);

watch(activeId, (id, prev) => {
  if (id) store.lastFlow[props.sessionId] = id;
  if (prev) {
    const idx = flows.value.findIndex((f) => f.id === prev);
    if (idx >= 0) flows.value[idx] = toPersist().find((f) => f.id === prev) ?? flows.value[idx];
  }
  applyFlow(flows.value.find((f) => f.id === id) ?? null);
});

watch(
  () => store.flowTick,
  (tick) => {
    if (!tick || tick.sessionId !== props.sessionId) return;
    const mine = !tick.flowId || tick.flowId === activeId.value;
    if (!mine) return;
    if (tick.type === "flow_done") paint();
    else paint(tick.nodeId, tick.message ?? "running");
  },
);

async function load() {
  try {
    flows.value = await invoke<FlowDef[]>("session_get_flows", { id: props.sessionId });
    // back to the flow that was open before the tab was left
    const flow =
      flows.value.find((f) => f.id === store.lastFlow[props.sessionId]) ?? flows.value[0] ?? null;
    activeId.value = flow?.id ?? null;
    applyFlow(flow);
    await store.syncRunningFlows(props.sessionId);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

onMounted(load);
onMounted(() => window.addEventListener("keydown", onKeydown));
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown);
  if (!saveTimer) return;
  // switching tabs within the debounce must not lose the edit; emit is ignored once unmounted
  clearTimeout(saveTimer);
  saveTimer = null;
  void flushSave().then(() => store.persistState().catch(() => {}));
});
watch(() => props.sessionId, load);

function onName(v: string) {
  if (!active.value) return;
  active.value.name = v;
  scheduleSave();
}

function onEnabled(v: boolean) {
  if (!active.value) return;
  active.value.enabled = v;
  scheduleSave();
}

async function addBlank() {
  const f = blankFlow(t("flow.untitled"));
  flows.value = [...flows.value, f];
  activeId.value = f.id;
  applyFlow(f);
  await flushSave();
}

async function duplicateFlow() {
  const current = toPersist().find((f) => f.id === activeId.value);
  if (!current) return;
  const copy = cloneFlow(current, `${current.name || t("flow.untitled")}${t("flow.copySuffix")}`);
  flows.value = [...flows.value, copy];
  activeId.value = copy.id;
  applyFlow(copy);
  await flushSave();
}

async function addPreset(kind: PresetKind) {
  const f = buildPreset(kind, props.catalog);
  f.name = t(`flow.preset.${kind}`);
  flows.value = [...flows.value, f];
  activeId.value = f.id;
  applyFlow(f);
  await flushSave();
}

async function removeFlow() {
  const id = activeId.value;
  if (!id) return;
  try {
    await ElMessageBox.confirm(t("flow.deleteConfirm"), t("msg.confirm"), {
      type: "warning",
    });
  } catch {
    return; // cancelled / 用户取消
  }
  flows.value = flows.value.filter((f) => f.id !== id);
  activeId.value = flows.value[0]?.id ?? null;
  applyFlow(flows.value[0] ?? null);
  await flushSave();
}

async function run() {
  if (!activeId.value) return;
  store.markFlowRunning(props.sessionId, activeId.value, true);
  dismissFailure();
  try {
    await invoke("flow_run", { id: props.sessionId, flowId: activeId.value });
  } catch (e) {
    if (!String(e).includes("flow already running")) {
      store.markFlowRunning(props.sessionId, activeId.value, false);
    }
    ElMessage.error(mapErr(e));
  }
}

async function stop() {
  if (!activeId.value) return;
  try {
    await invoke("flow_stop", { id: props.sessionId, flowId: activeId.value });
  } catch (e) {
    ElMessage.error(mapErr(e));
  }
}

function setDrag(ev: DragEvent, payload: DropPayload) {
  dragPayload = payload;
  draggingSend.value = payload.kind === "send";
  if (!ev.dataTransfer) return;
  const raw = JSON.stringify(payload);
  ev.dataTransfer.setData("text/plain", raw);
  ev.dataTransfer.setData(FLOW_DND, raw);
  ev.dataTransfer.effectAllowed = "copy";
}

function dragType(ev: DragEvent, type: FlowNodeType) {
  setDrag(ev, { kind: "node", type });
}

function dragMsg(ev: DragEvent, m: PrefabMessage) {
  setDrag(ev, {
    kind: "send",
    messageId: m.id,
    stream: m.stream,
    function: m.function,
    direction: m.direction,
    messageName: m.messageName,
  });
}

function endDrag() {
  draggingSend.value = false;
  window.setTimeout(() => {
    dragPayload = null;
  }, 0);
}

function readPayload(ev: DragEvent): DropPayload | null {
  const raw =
    ev.dataTransfer?.getData(FLOW_DND) ||
    ev.dataTransfer?.getData("text/plain") ||
    "";
  if (raw) {
    try {
      return JSON.parse(raw) as DropPayload;
    } catch {
      /* Tauri/WebKit may empty dataTransfer; use dragstart snapshot */
    }
  }
  return dragPayload;
}

function sendFields(p: DropPayload): Record<string, unknown> {
  return {
    messageId: p.messageId,
    stream: p.stream,
    function: p.function,
    direction: p.direction,
    messageName: p.messageName,
  };
}

function eventEl(ev: Event): HTMLElement | null {
  const t = ev.target;
  if (t instanceof HTMLElement) return t;
  if (t instanceof Text) return t.parentElement;
  return null;
}

function applyCatalogToNode(id: string, p: DropPayload): boolean {
  const n = nodes.value.find((x) => x.id === id);
  if (!n) return false;
  if (n.type === "send") {
    nodes.value = nodes.value.map((x) =>
      x.id === id
        ? {
            ...x,
            // field paths belong to one message
            data: { ...x.data, ...sendFields(p), sets: x.data.messageId === p.messageId ? x.data.sets : [] },
            selected: true,
          }
        : { ...x, selected: false },
    );
    edges.value = edges.value.map((e) => (e.selected ? { ...e, selected: false } : e));
    return true;
  }
  if (n.type === "wait") {
    nodes.value = nodes.value.map((x) =>
      x.id === id
        ? { ...x, data: { ...x.data, stream: p.stream, function: p.function }, selected: true }
        : { ...x, selected: false },
    );
    edges.value = edges.value.map((e) => (e.selected ? { ...e, selected: false } : e));
    return true;
  }
  if (n.type === "trigger" && (n.data as { kind?: string }).kind === "onInbound") {
    nodes.value = nodes.value.map((x) =>
      x.id === id
        ? { ...x, data: inboundPatch(x.data, { ...sendFields(p), id: p.messageId }), selected: true }
        : { ...x, selected: false },
    );
    edges.value = edges.value.map((e) => (e.selected ? { ...e, selected: false } : e));
    return true;
  }
  return false;
}

function nodeIdFromEvent(ev: DragEvent): string | null {
  return eventEl(ev)?.closest(".vue-flow__node")?.getAttribute("data-id") ?? null;
}

function onDragOver(ev: DragEvent) {
  ev.preventDefault();
  if (ev.dataTransfer) ev.dataTransfer.dropEffect = "copy";
}

function dropPos(ev?: DragEvent) {
  if (ev) {
    const p = screenToFlowCoordinate({ x: ev.clientX, y: ev.clientY });
    if (p && Number.isFinite(p.x) && Number.isFinite(p.y)) return p;
  }
  return { x: 200, y: 40 + nodes.value.length * 100 };
}

function nodeData(type: FlowNodeType): Record<string, unknown> {
  if (type === "trigger") return { kind: "manual" };
  if (type === "delay") return { ms: 1000 };
  if (type === "wait") return { stream: 1, function: 1, timeoutMs: 45000 };
  if (type === "setVar") return { name: "count", op: "set", value: "0" };
  if (type === "branch") {
    return { cases: [{ id: "then", combinator: "and", clauses: [newClause()] }] };
  }
  return {};
}

async function ensureFlow() {
  if (activeId.value) return;
  await addBlank();
}

function placeNode(partial: {
  type: string;
  position: { x: number; y: number };
  data: Record<string, unknown>;
}) {
  // `nodes` is the persisted source of truth; write it directly instead of via the store.
  const id = crypto.randomUUID();
  nodes.value = [
    ...nodes.value.map((n) => (n.selected ? { ...n, selected: false } : n)),
    { id, selected: true, ...partial },
  ];
}

async function addType(type: FlowNodeType, ev?: DragEvent) {
  await ensureFlow();
  placeNode({ type, position: dropPos(ev), data: nodeData(type) });
}

async function addSend(p: DropPayload, ev?: DragEvent) {
  await ensureFlow();
  placeNode({
    type: "send",
    position: dropPos(ev),
    data: {
      messageId: p.messageId,
      stream: p.stream,
      function: p.function,
      direction: p.direction,
      messageName: p.messageName,
    },
  });
}

async function onDrop(ev: DragEvent) {
  ev.preventDefault();
  ev.stopPropagation();
  const payload = readPayload(ev);
  if (!payload) return;
  if (eventEl(ev)?.closest(".flow-log")) return;
  const onSide = !!eventEl(ev)?.closest(".side");
  if (payload.kind === "send") {
    const hitId = nodeIdFromEvent(ev);
    if (hitId && applyCatalogToNode(hitId, payload)) return;
    if (onSide) {
      const id = selected.value?.id;
      if (id && applyCatalogToNode(id, payload)) return;
    }
    await addSend(payload, ev);
    return;
  }
  if (onSide) return;
  await addType(payload.type ?? "delay", ev);
}

function patchNode(data: Record<string, unknown>) {
  const id = selected.value?.id;
  if (!id) return;
  nodes.value = nodes.value.map((n) => (n.id === id ? { ...n, data } : n));
}

function removeNode() {
  const id = selected.value?.id;
  if (!id) return;
  nodes.value = nodes.value.filter((n) => n.id !== id);
  edges.value = edges.value.filter((e) => e.source !== id && e.target !== id);
}

function removeOutlet(handle: string) {
  const id = selected.value?.id;
  if (!id) return;
  edges.value = edges.value.filter((e) => e.source !== id || e.sourceHandle !== handle);
}

function removeEdge() {
  const id = selectedEdge.value?.id;
  if (!id) return;
  removeEdges(id);
}

function onEdgeClick() {
  nodes.value = nodes.value.map((n) => (n.selected ? { ...n, selected: false } : n));
}
</script>

<template>
  <div
    class="flow-ws"
    :class="{ 'is-dragging-send': draggingSend }"
    @dragover.capture="onDragOver"
    @drop.capture="onDrop"
    @dragend.capture="endDrag"
  >
    <header class="bar">
      <el-select
        v-model="activeId"
        size="small"
        class="flow-sel"
        :placeholder="t('flow.noFlow')"
      >
        <el-option v-for="f in flows" :key="f.id" :label="f.name || t('flow.untitled')" :value="f.id" />
      </el-select>
      <el-input
        v-if="active"
        :model-value="active.name"
        size="small"
        class="name"
        @input="onName"
      />
      <el-tooltip v-if="active" :content="t('flow.autoHint')" placement="bottom">
        <el-switch
          :model-value="active.enabled"
          size="small"
          :active-text="t('flow.auto')"
          @change="(v: boolean) => onEnabled(v)"
        />
      </el-tooltip>
      <el-tag v-if="active" size="small" :type="isRunning ? 'success' : 'info'" effect="plain">
        {{ isRunning ? t("flow.statusRunning") : t("flow.statusIdle") }}
      </el-tag>
      <el-button size="small" type="primary" :disabled="!active || !canRun || isRunning" @click="run">
        {{ t("flow.run") }}
      </el-button>
      <el-button size="small" :disabled="!isRunning" @click="stop">{{ t("flow.stop") }}</el-button>
      <el-button size="small" @click="addBlank">{{ t("flow.new") }}</el-button>
      <el-button size="small" :disabled="!active" @click="duplicateFlow">
        {{ t("flow.duplicate") }}
      </el-button>
      <el-dropdown size="small" @command="addPreset">
        <el-button size="small">{{ t("flow.presetBtn") }}</el-button>
        <template #dropdown>
          <el-dropdown-menu>
            <el-dropdown-item command="online">{{ t("flow.preset.online") }}</el-dropdown-item>
            <el-dropdown-item command="alarm">{{ t("flow.preset.alarm") }}</el-dropdown-item>
            <el-dropdown-item command="recipe">{{ t("flow.preset.recipe") }}</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
      <el-button size="small" @click="varsOpen = true">{{ t("flow.varsBtn") }}</el-button>
      <el-button size="small" text type="danger" :disabled="!active" @click="removeFlow">
        {{ t("flow.delete") }}
      </el-button>
      <el-button size="small" :disabled="!undoStack.length" :title="'⌘Z / Ctrl+Z'" @click="undoRemove">
        {{ t("flow.undoDelete") }}
      </el-button>
      <el-button
        size="small"
        :aria-pressed="store.flowLogOpen"
        :type="store.flowLogOpen ? 'primary' : ''"
        :plain="store.flowLogOpen"
        @click="store.flowLogOpen = !store.flowLogOpen"
      >
        {{ t("log.title") }}
      </el-button>
      <span v-if="saving" class="ui-muted">{{ t("flow.saving") }}</span>
    </header>

    <div class="body">
      <aside class="pal">
        <div class="sec ui-heading">{{ t("flow.palette") }}</div>
        <div
          v-for="item in paletteTypes"
          :key="item.type"
          class="chip"
          draggable="true"
          @dragstart="dragType($event, item.type)"
          @dragend="endDrag"
          @click="addType(item.type)"
        >
          {{ item.label }}
        </div>
        <div class="sec ui-heading">{{ t("flow.catalog") }}</div>
        <el-input v-model="filter" size="small" :placeholder="t('library.filter')" />
        <div class="msgs">
          <div
            v-for="m in paletteMsgs"
            :key="m.id"
            class="msg"
            draggable="true"
            @dragstart="dragMsg($event, m)"
            @dragend="endDrag"
            @click="addSend({ kind: 'send', messageId: m.id, stream: m.stream, function: m.function, direction: m.direction, messageName: m.messageName })"
          >
            <DirectionMark :direction="m.direction" />
            <span class="sf ui-mono">{{ sxFy(m) }}</span>
            <span class="mn ui-ellipsis" :title="m.messageName">{{ m.messageName }}</span>
          </div>
        </div>
      </aside>

      <div class="canvas">
        <VueFlow
          :id="flowCanvasId"
          v-model:nodes="nodes"
          v-model:edges="edges"
          :node-types="nodeTypes"
          fit-view-on-init
          :delete-key-code="['Backspace', 'Delete']"
          :default-edge-options="{ type: 'smoothstep', selectable: true, deletable: true }"
          @edge-click="onEdgeClick"
        >
          <Background :gap="16" />
          <Controls />
        </VueFlow>
        <div v-if="failure" class="fail" role="alert">
          <span>
            <strong v-if="failedNode">{{ failedNode }}：</strong>{{ failure.message }}
          </span>
          <el-button size="small" text :aria-label="t('flow.dismiss')" @click="dismissFailure">×</el-button>
        </div>
      </div>

      <aside class="side" :class="{ 'is-drop': draggingSend }">
        <FlowInspector
          :node="selected"
          :edge="selectedEdge"
          :ancestors="ancestors"
          :catalog="catalog"
          @remove-outlet="removeOutlet"
          @patch="patchNode"
          @remove="removeNode"
          @remove-edge="removeEdge"
        />
      </aside>

      <section v-if="store.flowLogOpen" class="flow-log">
        <MessageLog
          :entries="logs"
          @clear="emit('clearLogs')"
          @export="emit('exportLogs', $event)"
          @resend-sml="emit('resendSml', $event)"
          @save-to-library="emit('saveToLibrary', $event)"
        />
      </section>
    </div>

    <SessionVarsDialog
      v-model="varsOpen"
      :session-id="sessionId"
      @persist="emit('persist')"
    />
  </div>
</template>

<style scoped>
.flow-ws {
  display: grid;
  grid-template-rows: auto minmax(0, 1fr);
  min-height: 0;
  height: 100%;
  background: var(--panel);
}

.bar {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-2);
  border-bottom: 1px solid var(--border);
  flex-wrap: wrap;
}

.flow-sel {
  width: 160px;
}

.name {
  width: 160px;
}

.bar :deep(.el-switch__label) {
  font-size: var(--text-sm);
  color: var(--muted);
}

.body {
  display: grid;
  grid-template-columns: 220px minmax(0, 1fr) 260px;
  grid-template-rows: minmax(0, 1fr) auto;
  min-height: 0;
}

/* the palette keeps the full height; the log sits under the canvas and inspector */
.pal {
  grid-row: 1 / -1;
}

.pal,
.side {
  border-right: 1px solid var(--border);
  min-height: 0;
  overflow: auto;
  background: var(--panel);
}

/* nodes and filter stay put; only the message list scrolls (whole column on very short windows) */
.pal {
  display: flex;
  flex-direction: column;
}

.pal > * {
  flex-shrink: 0;
}

.side {
  border-right: none;
  border-left: 1px solid var(--border);
}

.side.is-drop,
.flow-ws.is-dragging-send :deep(.vue-flow__node .fn.send) {
  outline: 2px dashed var(--el-color-primary);
  outline-offset: -2px;
}

.sec {
  padding: var(--space-3) var(--space-3) var(--space-1);
  letter-spacing: 0.32px;
}

.chip {
  display: block;
  width: calc(100% - 16px);
  margin: var(--space-1) var(--space-2);
  padding: var(--space-2);
  border: 1px solid var(--border);
  background: var(--btn-bg);
  color: inherit;
  cursor: grab;
  text-align: left;
  font: inherit;
  font-size: var(--text-sm);
  user-select: none;
}

.chip:hover {
  background: var(--surface-hover);
}

.pal > .msgs {
  flex: 1 0 0;
  min-height: 120px;
  overflow: auto;
  padding: var(--space-1) var(--space-2) var(--space-2);
}

.msg {
  display: flex;
  gap: var(--space-2);
  padding: var(--space-1) var(--space-2);
  cursor: grab;
  font-size: var(--text-sm);
}

.msg:hover {
  background: var(--surface-hover);
}

.sf {
  flex-shrink: 0;
  color: var(--sf-color);
}

.mn {
  color: var(--muted);
}

.canvas {
  position: relative;
  min-width: 0;
  min-height: 0;
}

.flow-log {
  grid-column: 2 / -1;
  /* gives way to the canvas in short windows: 240px at 800 high, 120px at the 600 minimum */
  height: clamp(120px, 100vh - 560px, 240px);
  min-height: 0;
  min-width: 0;
}

.fail {
  position: absolute;
  top: 8px;
  left: 8px;
  right: 8px;
  z-index: 5;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  padding: var(--space-2) var(--space-3);
  border: 1px solid var(--border);
  border-left: 2px solid var(--danger);
  background: var(--panel);
  font-size: var(--text-sm);
  word-break: break-word;
}

.canvas :deep(.vue-flow) {
  background: var(--surface-2);
}

.canvas :deep(.vue-flow__controls) {
  box-shadow: none;
  border: 1px solid var(--border);
  overflow: hidden;
}

.canvas :deep(.vue-flow__controls-button) {
  background: var(--panel);
  border-bottom-color: var(--border);
  fill: var(--text);
}

.canvas :deep(.vue-flow__edge-path) {
  stroke: var(--muted);
}

.canvas :deep(.vue-flow__edge.selected .vue-flow__edge-path) {
  stroke: var(--el-color-primary);
  stroke-width: 2.5;
}

.canvas :deep(.fn) {
  min-width: 160px;
  padding: var(--space-2) var(--space-3) var(--space-3);
  border: 1px solid var(--border);
  background: var(--panel);
  font-size: var(--text-sm);
  letter-spacing: 0.32px;
}

.canvas :deep(.fn .k) {
  color: var(--muted);
}

.canvas :deep(.fn .v) {
  font-size: var(--text-md);
  font-weight: 600;
  letter-spacing: 0.16px;
  margin-top: var(--space-1);
}

.canvas :deep(.fn .sub) {
  max-width: 224px;
  margin-top: var(--space-1);
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.canvas :deep(.fn.trigger) {
  border-top: 2px solid var(--el-color-primary);
}

.canvas :deep(.fn.branch) {
  border-top: 2px solid var(--text);
}

/* one cell per branch outlet, split by hairlines */
.canvas :deep(.fn .handles) {
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
  margin: var(--space-2) calc(-1 * var(--space-3)) calc(-1 * var(--space-3));
  border-top: 1px solid var(--border);
  text-align: center;
  color: var(--muted);
}

.canvas :deep(.fn .handles span) {
  padding: var(--space-2) var(--space-1);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.canvas :deep(.fn .handles span + span) {
  border-left: 1px solid var(--border);
}

.canvas :deep(.fn.timed) {
  padding-right: var(--space-5);
}

/* "T" marks the timeout outlet; the full word is its tooltip */
.canvas :deep(.fn .timeout-tag) {
  position: absolute;
  top: 50%;
  right: 8px;
  width: 16px;
  transform: translateY(-50%);
  background: var(--status-wait-bg);
  color: var(--status-wait-fg);
  font-family: var(--font-mono);
  line-height: 16px;
  text-align: center;
}

/* square connection points */
.canvas :deep(.vue-flow__handle) {
  width: 8px;
  height: 8px;
  min-width: 0;
  min-height: 0;
  border: 1px solid var(--border-strong);
  border-radius: 0;
  background: var(--panel);
}

.canvas :deep(.vue-flow__handle:hover),
.canvas :deep(.vue-flow__handle.connecting) {
  border-color: var(--el-color-primary);
  background: var(--el-color-primary);
}

/* run states below override the selection ring */
.canvas :deep(.vue-flow__node.selected .fn),
.canvas :deep(.vue-flow__node.is-running .fn),
.canvas :deep(.vue-flow__node.is-then .fn) {
  outline: 2px solid var(--el-color-primary);
}

.canvas :deep(.vue-flow__node.is-ok .fn) {
  outline: 2px solid var(--ar-dot);
}

.canvas :deep(.vue-flow__node.is-else .fn) {
  outline: 2px solid var(--el-color-warning);
}

.canvas :deep(.vue-flow__node.is-failed .fn) {
  outline: 2px solid var(--danger);
}
</style>
