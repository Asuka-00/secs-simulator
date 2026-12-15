<script setup lang="ts">
/**
 * Active session workspace: connection + message tree + log + dialogs.
 * 当前会话工作区：连接 + 消息树 + 日志 + 弹窗。
 */
import { computed, onMounted, provide, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { invoke } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  LogEntry,
  MessageCatalog,
  PrefabMessage,
  SessionConfig,
  SessionSummary,
} from "../types/session";
import { emptyCatalog, sxFy } from "../types/session";
import ConnectionBar from "./ConnectionBar.vue";
import MessageLibrary from "./MessageLibrary.vue";
import MessageLog from "./MessageLog.vue";
import MessagePropertyDialog from "./MessagePropertyDialog.vue";
import MessageBodyDialog from "./MessageBodyDialog.vue";
import SmlSendDialog from "./SmlSendDialog.vue";
import FlowWorkspace from "./flow/FlowWorkspace.vue";
import { messageLeafLabel } from "../utils/messageTree";
import DirectionMark from "./DirectionMark.vue";

const { t } = useI18n();

const props = defineProps<{
  summary: SessionSummary;
  config: SessionConfig;
  logs: LogEntry[];
  busy?: boolean;
}>();

const emit = defineEmits<{
  save: [config: SessionConfig];
  open: [config: SessionConfig];
  close: [];
  clearLogs: [];
  refreshLogs: [];
  persist: [];
}>();

provide("sessionRole", computed(() => props.config.role));

const catalog = ref<MessageCatalog>(emptyCatalog());
const selectedId = ref<string | null>(null);
const localBusy = ref(false);
const tab = ref<"messages" | "flow">("messages");

const propOpen = ref(false);
const bodyOpen = ref(false);
const smlOpen = ref(false);
const smlPrefill = ref<{ text: string; seq: number } | null>(null);
const editing = ref<PrefabMessage | null>(null);

const selected = computed(
  () => catalog.value.messages.find((m) => m.id === selectedId.value) ?? null,
);

const canSend = computed(
  () => props.summary.open && props.summary.hsmsState === "Selected",
);

async function loadCatalog() {
  try {
    catalog.value = await invoke<MessageCatalog>("session_get_catalog", {
      id: props.summary.id,
    });
    if (
      selectedId.value &&
      !catalog.value.messages.some((m) => m.id === selectedId.value)
    ) {
      selectedId.value = catalog.value.messages[0]?.id ?? null;
    } else if (!selectedId.value && catalog.value.messages[0]) {
      selectedId.value = catalog.value.messages[0].id;
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

watch(
  () => props.summary.id,
  async () => {
    selectedId.value = null;
    await loadCatalog();
  },
);

onMounted(loadCatalog);

async function onImportSmd(file: File) {
  localBusy.value = true;
  try {
    const xml = await file.text();
    catalog.value = await invoke<MessageCatalog>("session_import_smd", {
      id: props.summary.id,
      xml,
      source: file.name,
    });
    selectedId.value = catalog.value.messages[0]?.id ?? null;
    emit("persist");
    ElMessage.success(
      t("msg.imported", {
        count: catalog.value.messages.length,
        file: file.name,
      }),
    );
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    localBusy.value = false;
  }
}

async function onAdd() {
  try {
    const blank = await invoke<PrefabMessage>("session_new_blank_message");
    catalog.value = await invoke<MessageCatalog>("session_upsert_message", {
      id: props.summary.id,
      message: blank,
    });
    selectedId.value = blank.id;
    editing.value = blank;
    propOpen.value = true;
    emit("persist");
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function onEditProperty(message: PrefabMessage) {
  editing.value = { ...message };
  propOpen.value = true;
}

function onEditBody(message: PrefabMessage) {
  editing.value = { ...message };
  bodyOpen.value = true;
}

async function onSaveMessage(message: PrefabMessage) {
  localBusy.value = true;
  try {
    catalog.value = await invoke<MessageCatalog>("session_upsert_message", {
      id: props.summary.id,
      message,
    });
    selectedId.value = message.id;
    editing.value = message;
    emit("persist");
    ElMessage.success(t("msg.messageSaved"));
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    localBusy.value = false;
  }
}

async function onSendMessage(message: PrefabMessage) {
  if (!canSend.value) {
    ElMessage.warning(t("msg.sendNeedSelected"));
    return;
  }
  try {
    catalog.value = await invoke<MessageCatalog>("session_upsert_message", {
      id: props.summary.id,
      message,
    });
    const res = await invoke<{
      summary: string;
      waiting?: boolean;
      reply?: { summary: string };
    }>("session_send_message", { id: props.summary.id, message });
    emit("refreshLogs");
    if (res.waiting) {
      ElMessage.info(t("msg.sentWaiting", { summary: res.summary }));
    } else if (res.reply) {
      ElMessage.success(
        t("msg.sentReply", { summary: res.summary, reply: res.reply.summary }),
      );
    } else {
      ElMessage.success(t("msg.sent", { summary: res.summary }));
    }
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onCopyMessage(message: PrefabMessage) {
  try {
    const blank = await invoke<PrefabMessage>("session_new_blank_message");
    const copy: PrefabMessage = {
      ...message,
      id: blank.id,
      messageName: `${message.messageName || sxFy(message)}_Copy`,
    };
    catalog.value = await invoke<MessageCatalog>("session_upsert_message", {
      id: props.summary.id,
      message: copy,
    });
    selectedId.value = copy.id;
    emit("persist");
    ElMessage.success(t("msg.messageCopied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onRemoveMessage(id: string) {
  try {
    await ElMessageBox.confirm(t("msg.deleteMessage"), t("msg.confirm"), {
      type: "warning",
    });
    catalog.value = await invoke<MessageCatalog>("session_remove_message", {
      id: props.summary.id,
      messageId: id,
    });
    if (selectedId.value === id) {
      selectedId.value = catalog.value.messages[0]?.id ?? null;
    }
    emit("persist");
  } catch {
    /* cancelled / 用户取消 */
  }
}

async function onToggleAutoReply(id: string, value: boolean) {
  const msg = catalog.value.messages.find((m) => m.id === id);
  if (!msg) return;
  try {
    catalog.value = await invoke<MessageCatalog>("session_upsert_message", {
      id: props.summary.id,
      message: { ...msg, autoReply: value },
    });
    emit("persist");
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onExportSmd() {
  try {
    const path = await invoke<string>("session_save_smd", { id: props.summary.id });
    await ElMessageBox.confirm(t("msg.smdSaved", { path }), t("library.exportSmd"), {
      confirmButtonText: t("scenario.reveal"),
      cancelButtonText: t("scenario.done"),
    });
    await revealItemInDir(path);
  } catch (e) {
    if (e !== "cancel" && e !== "close") ElMessage.error(String(e));
  }
}

async function onExportLogs(format: "text" | "json") {
  try {
    const path = await invoke<string>("session_save_logs", {
      id: props.summary.id,
      format,
    });
    await ElMessageBox.confirm(t("log.exported", { path }), t("log.export"), {
      confirmButtonText: t("scenario.reveal"),
      cancelButtonText: t("scenario.done"),
    });
    await revealItemInDir(path);
  } catch (e) {
    if (e !== "cancel" && e !== "close") ElMessage.error(String(e));
  }
}

function onResendSml(text: string) {
  smlPrefill.value = { text, seq: (smlPrefill.value?.seq ?? 0) + 1 };
  smlOpen.value = true;
}

async function onSaveLogToLibrary(entry: LogEntry) {
  const sml = entry.source ?? entry.sml;
  if (!sml) return;
  try {
    const res = await invoke<{ message: PrefabMessage; catalog: MessageCatalog }>(
      "session_add_message_from_sml",
      {
        id: props.summary.id,
        sml,
        logDir: entry.direction,
      },
    );
    catalog.value = res.catalog;
    selectedId.value = res.message.id;
    emit("persist");
    ElMessage.success(t("msg.addedFromLog", { name: res.message.messageName }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function onSaveConfig(config: SessionConfig) {
  emit("save", config);
}
</script>

<template>
  <div class="session-view">
    <ConnectionBar
      :session-id="summary.id"
      :config="config"
      :open="summary.open"
      :hsms-state="summary.hsmsState"
      :busy="busy || localBusy"
      @save="onSaveConfig"
      @open="emit('open', $event)"
      @close="emit('close')"
      @refresh-logs="emit('refreshLogs')"
      @persist="emit('persist')"
    />

    <div class="tab-bar ui-tabs">
      <button
        type="button"
        :class="{ on: tab === 'messages' }"
        @click="tab = 'messages'"
      >
        {{ t("workspace.messages") }}
      </button>
      <button type="button" :class="{ on: tab === 'flow' }" @click="tab = 'flow'">
        {{ t("workspace.flow") }}
      </button>
    </div>

    <div v-if="tab === 'messages'" class="workspace">
      <aside class="msg-col">
        <MessageLibrary
          :messages="catalog.messages"
          :selected-id="selectedId"
          :source="catalog.source"
          :can-send="canSend"
          @select="selectedId = $event"
          @import-smd="onImportSmd"
          @export-smd="onExportSmd"
          @add="onAdd"
          @edit-property="onEditProperty"
          @edit-body="onEditBody"
          @send="onSendMessage"
          @copy="onCopyMessage"
          @remove="onRemoveMessage"
          @toggle-auto-reply="onToggleAutoReply"
        />
      </aside>

      <section class="right-col">
        <div class="selection-bar">
          <template v-if="selected">
            <DirectionMark :direction="selected.direction" />
            <span class="sel-label ui-mono ui-ellipsis" :title="messageLeafLabel(selected)">
              {{ messageLeafLabel(selected) }}
            </span>
            <span v-if="selected.autoReply" class="ui-tag is-ok">AR</span>
            <span v-if="selected.wait" class="ui-tag is-warn">W</span>
          </template>
          <span v-else class="ui-muted">{{ t("selection.hint") }}</span>
          <div class="sel-actions">
            <el-button size="small" @click="smlOpen = true">{{ t("sml.title") }}</el-button>
            <template v-if="selected">
              <el-button size="small" @click="onEditProperty(selected)">
                {{ t("selection.property") }}
              </el-button>
              <el-button size="small" @click="onEditBody(selected)">
                {{ t("selection.body") }}
              </el-button>
              <el-button
                size="small"
                type="primary"
                :disabled="!canSend || busy || localBusy"
                :loading="localBusy"
                @click="onSendMessage(selected)"
              >
                {{ t("selection.send") }}
              </el-button>
            </template>
          </div>
        </div>

        <div class="log-col">
          <MessageLog
            :entries="logs"
            :session-name="summary.name"
            @clear="emit('clearLogs')"
            @export="onExportLogs"
            @resend-sml="onResendSml"
            @save-to-library="onSaveLogToLibrary"
          />
        </div>
      </section>
    </div>

    <FlowWorkspace
      v-if="tab === 'flow'"
      :session-id="summary.id"
      :catalog="catalog.messages"
      :can-run="canSend"
      :logs="logs"
      @clear-logs="emit('clearLogs')"
      @export-logs="onExportLogs"
      @resend-sml="onResendSml"
      @save-to-library="onSaveLogToLibrary"
      @persist="emit('persist')"
    />

    <MessagePropertyDialog
      v-model="propOpen"
      :message="editing"
      @save="onSaveMessage"
    />
    <SmlSendDialog
      v-model="smlOpen"
      :session-id="summary.id"
      :can-send="canSend"
      :prefill="smlPrefill"
    />
    <MessageBodyDialog
      v-model="bodyOpen"
      :message="editing"
      @save="onSaveMessage"
    />
  </div>
</template>

<style scoped>
.session-view {
  display: grid;
  grid-template-rows: auto auto minmax(0, 1fr);
  height: 100%;
  min-height: 0;
}

.workspace {
  display: grid;
  grid-template-columns: minmax(260px, 32%) minmax(0, 1fr);
  min-height: 0;
  overflow: hidden;
}

.msg-col {
  min-height: 0;
  min-width: 0;
  overflow: hidden;
}

.right-col {
  display: grid;
  grid-template-rows: auto minmax(0, 1fr);
  min-height: 0;
  min-width: 0;
  overflow: hidden;
}

.selection-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-2) var(--space-3);
  border-bottom: 1px solid var(--border);
  background: var(--panel);
  flex-shrink: 0;
  min-height: 40px;
}

.sel-label {
  flex: 1;
  min-width: 180px;
  font-size: var(--text-sm);
}

.sel-actions {
  display: flex;
  gap: var(--space-2);
  flex-shrink: 0;
  margin-left: auto;
}

.log-col {
  min-height: 0;
  overflow: hidden;
}

.log-col :deep(.log) {
  border-top: none;
  height: 100%;
}
</style>
