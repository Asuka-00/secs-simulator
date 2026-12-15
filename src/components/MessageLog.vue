<script setup lang="ts">
/**
 * Transaction log list + detail pane (SystemBytes pairing, RTT, export, resend, save-to-lib).
 * 事务日志列表与详情面板（事务配对、耗时、导出、编辑重发、存到消息库）。
 */
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { LogEntry } from "../types/session";
import { formatSystemBytes, isLinktestEntry, pairTransactions } from "../utils/logPairing";
import UiPanelHeader from "../ui/UiPanelHeader.vue";

const props = defineProps<{
  entries: LogEntry[];
  sessionName?: string;
}>();

const emit = defineEmits<{
  clear: [];
  export: [format: "text" | "json"];
  resendSml: [sml: string];
  saveToLibrary: [entry: LogEntry];
}>();

const { t } = useI18n();
const filter = ref("");
const dir = ref<"all" | "tx" | "rx" | "system">("all");
const hideLinktest = ref(false);
const selectedId = ref<string | null>(null);

const pairs = computed(() => pairTransactions(props.entries));

const filtered = computed(() => {
  const q = filter.value.trim().toLowerCase();
  return props.entries.filter((e) => {
    if (hideLinktest.value && isLinktestEntry(e)) return false;
    if (dir.value !== "all" && e.direction !== dir.value) return false;
    if (!q) return true;
    const sys = e.systemBytes != null ? formatSystemBytes(e.systemBytes) : "";
    const hay = `${e.summary} ${sys} ${e.sml ?? ""} ${e.hex ?? ""}`.toLowerCase();
    return hay.includes(q);
  });
});

const selected = computed(
  () => props.entries.find((e) => e.id === selectedId.value) ?? null,
);

const selectedPair = computed(() =>
  selectedId.value ? (pairs.value.get(selectedId.value) ?? null) : null,
);

const rows = ref<HTMLElement | null>(null);
let follow = true;

function onScroll() {
  const el = rows.value;
  if (el) follow = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
}

function scrollToLatest() {
  if (follow && rows.value) rows.value.scrollTop = rows.value.scrollHeight;
}

watch(() => filtered.value[filtered.value.length - 1]?.id, scrollToLatest, { flush: "post" });
onMounted(scrollToLatest);

function time(ms: number) {
  const d = new Date(ms);
  return (
    d.toLocaleTimeString(undefined, { hour12: false }) +
    "." +
    String(d.getMilliseconds()).padStart(3, "0")
  );
}

function dirLabel(d: string) {
  if (d === "tx") return t("log.tx");
  if (d === "rx") return t("log.rx");
  if (d === "system") return t("log.sys");
  return d;
}

/** Title without trailing " W" / 去掉末尾 W 后的标题 */
function summaryTitle(e: LogEntry): string {
  return e.summary.replace(/\s+W\b/, "").trim();
}

function hasWbit(e: LogEntry): boolean {
  return e.wbit === true || /\sW\b/.test(e.summary);
}

function rttLabel(e: LogEntry): string {
  const p = pairs.value.get(e.id);
  if (!p || p.role !== "reply") return "";
  return `${p.rttMs}ms`;
}

async function jumpToPair() {
  const pairId = selectedPair.value?.pairId;
  if (!pairId) return;
  selectedId.value = pairId;
  await nextTick();
  const target = rows.value?.querySelector(`[data-log-id="${pairId}"]`);
  if (target instanceof HTMLElement) {
    target.scrollIntoView({ block: "nearest" });
  }
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    /* ignore */
  }
}
</script>

<template>
  <div class="log">
    <UiPanelHeader bar :title="t('log.title')" :count="filtered.length">
      <el-select v-model="dir" size="small" class="w-dir">
        <el-option :label="t('log.all')" value="all" />
        <el-option :label="t('log.tx')" value="tx" />
        <el-option :label="t('log.rx')" value="rx" />
        <el-option :label="t('log.sys')" value="system" />
      </el-select>
      <el-input
        v-model="filter"
        size="small"
        clearable
        :placeholder="t('log.search')"
        class="w-search"
      />
      <el-checkbox v-model="hideLinktest" size="small" class="chk-lt">
        {{ t("log.hideLinktest") }}
      </el-checkbox>
      <el-dropdown trigger="click" @command="(fmt: 'text' | 'json') => emit('export', fmt)">
        <el-button size="small" :disabled="entries.length === 0">
          {{ t("log.export") }}
        </el-button>
        <template #dropdown>
          <el-dropdown-menu>
            <el-dropdown-item command="text">{{ t("log.exportText") }}</el-dropdown-item>
            <el-dropdown-item command="json">{{ t("log.exportJson") }}</el-dropdown-item>
          </el-dropdown-menu>
        </template>
      </el-dropdown>
      <el-button size="small" text type="danger" @click="emit('clear')">
        {{ t("log.clear") }}
      </el-button>
    </UiPanelHeader>

    <div class="log-body" :class="{ 'has-detail': !!selected }">
      <div ref="rows" class="rows ui-mono" @scroll="onScroll">
        <button
          v-for="e in filtered"
          :key="e.id"
          :data-log-id="e.id"
          type="button"
          class="row"
          :class="[
            e.direction,
            {
              active: e.id === selectedId,
              paired: !!selectedPair && e.id === selectedPair.pairId,
            },
          ]"
          @click="selectedId = e.id === selectedId ? null : e.id"
        >
          <span class="t">{{ time(e.timestampMs) }}</span>
          <span class="d">{{ dirLabel(e.direction) }}</span>
          <span class="ui-ellipsis" :title="e.summary">{{ e.summary }}</span>
          <span v-if="rttLabel(e)" class="rtt ui-muted">{{ rttLabel(e) }}</span>
        </button>
        <div v-if="filtered.length === 0" class="ui-empty">{{ t("log.empty") }}</div>
      </div>
      <div v-if="selected" class="detail">
        <div class="detail-head">
          <div class="detail-summary">
            <span class="sf">{{ summaryTitle(selected) }}</span>
            <span v-if="hasWbit(selected)" class="ui-tag is-warn">W</span>
            <span v-if="selected.systemBytes != null" class="ui-muted ui-mono">
              {{ t("log.sysBytes", { sys: formatSystemBytes(selected.systemBytes) }) }}
            </span>
            <span v-if="selectedPair" class="ui-tag is-ok">
              {{ t("log.rtt", { ms: selectedPair.rttMs }) }}
            </span>
          </div>
          <div class="detail-actions">
            <el-button v-if="selectedPair" size="small" text @click="jumpToPair">
              {{ t("log.jumpPair") }}
            </el-button>
            <el-button
              v-if="selected.sml"
              size="small"
              text
              @click="emit('resendSml', selected.source ?? selected.sml!)"
            >
              {{ t("log.editSend") }}
            </el-button>
            <el-button
              v-if="selected.sml"
              size="small"
              text
              @click="emit('saveToLibrary', selected)"
            >
              {{ t("log.saveToLib") }}
            </el-button>
            <el-button
              v-if="selected.sml"
              size="small"
              text
              @click="copy(selected.source ?? selected.sml!)"
            >
              {{ t("log.copySml") }}
            </el-button>
            <el-button
              v-if="selected.hex"
              size="small"
              text
              @click="copy(selected.hex!)"
            >
              {{ t("log.copyHex") }}
            </el-button>
          </div>
        </div>
        <pre v-if="!selected.sml && !selected.hex" class="ui-code">{{ selected.summary }}</pre>
        <pre v-if="selected.sml" class="ui-code">{{ selected.sml }}</pre>
        <pre v-if="selected.hex" class="ui-code hex">{{ selected.hex }}</pre>
      </div>
    </div>
  </div>
</template>

<style scoped>
.log {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  border-top: 1px solid var(--border);
  background: var(--panel);
}

.w-dir {
  width: 76px;
}

.w-search {
  width: 96px;
}

.chk-lt {
  margin-right: 0;
  flex-shrink: 0;
}

.log-body {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: 1fr;
  grid-template-rows: 1fr;
}

.log-body.has-detail {
  grid-template-rows: minmax(0, 1fr) minmax(140px, 40%);
}

.rows {
  overflow: auto;
  font-size: var(--text-sm);
}

.row {
  width: 100%;
  display: grid;
  grid-template-columns: 88px 32px 1fr auto;
  gap: var(--space-2);
  padding: 2px var(--space-2);
  border: none;
  border-bottom: 1px solid var(--log-row-border);
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
  font: inherit;
}

.row:hover,
.row.active {
  background: var(--surface-hover);
}

.row.paired {
  background: var(--log-paired-bg);
}

.row.tx .d { color: var(--status-ok-fg); }
.row.rx .d { color: var(--arr-h2e-fg); }
.row.system .d { color: var(--sys-color); }

.t { color: var(--muted); }

.rtt {
  text-align: right;
  flex-shrink: 0;
}

.detail {
  border-top: 1px solid var(--border);
  overflow: auto;
  padding: var(--space-2) var(--space-2);
  background: var(--code-bg);
  min-height: 0;
}

.detail-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-2);
  margin-bottom: var(--space-2);
  font-size: var(--text-sm);
}

.detail-summary {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2);
  min-width: 0;
  flex: 1 1 auto;
  font-weight: 600;
}

.detail-summary .sf {
  white-space: pre-wrap;
  word-break: break-word;
}

.detail-actions {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-1);
  flex-shrink: 0;
}

.ui-code {
  margin-bottom: var(--space-2);
}

.ui-code.hex {
  color: var(--pre-hex-color);
}
</style>
