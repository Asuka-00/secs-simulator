<script setup lang="ts">
/**
 * Message catalog tree + context menu.
 * 消息目录树 + 右键菜单。
 */
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { PrefabMessage } from "../types/session";
import {
  buildMessageTree,
  filterTree,
  type MsgTreeNode,
} from "../utils/messageTree";
import { sxFy } from "../types/session";
import { messageTitle } from "../utils/messageTree";
import DirectionMark from "./DirectionMark.vue";
import UiPanelHeader from "../ui/UiPanelHeader.vue";
import UiFilePicker from "../ui/UiFilePicker.vue";

const { t } = useI18n();

const props = defineProps<{
  messages: PrefabMessage[];
  selectedId: string | null;
  source?: string;
  canSend?: boolean;
}>();

const emit = defineEmits<{
  select: [id: string];
  importSmd: [file: File];
  exportSmd: [];
  add: [];
  editProperty: [message: PrefabMessage];
  editBody: [message: PrefabMessage];
  send: [message: PrefabMessage];
  copy: [message: PrefabMessage];
  remove: [id: string];
  toggleAutoReply: [id: string, value: boolean];
}>();

const filter = ref("");
const filePicker = ref<InstanceType<typeof UiFilePicker> | null>(null);
const treeRef = ref<{ setCurrentKey?: (k: string | null) => void } | null>(null);

const treeData = computed(() => {
  const all = buildMessageTree(props.messages);
  return filterTree(all, filter.value);
});

watch(
  () => props.selectedId,
  async (id) => {
    await nextTick();
    treeRef.value?.setCurrentKey?.(id);
  },
);

// Context menu / 右键菜单状态
const menu = ref({
  visible: false,
  x: 0,
  y: 0,
  message: null as PrefabMessage | null,
});

function hideMenu() {
  menu.value.visible = false;
}

function showMenu(e: MouseEvent, msg: PrefabMessage) {
  e.preventDefault();
  e.stopPropagation();
  menu.value = {
    visible: true,
    x: e.clientX,
    y: e.clientY,
    message: msg,
  };
}

function onTreeContext(e: Event, data: MsgTreeNode) {
  if (!data.message) return;
  showMenu(e as MouseEvent, data.message);
  emit("select", data.message.id);
}

function onNodeClick(data: MsgTreeNode) {
  if (data.message) {
    emit("select", data.message.id);
  }
}

function onNodeDblClick(data: MsgTreeNode) {
  if (data.kind === "message" && data.message) {
    emit("select", data.message.id);
    emit("editProperty", data.message);
  } else if (data.kind === "body" && data.message) {
    emit("select", data.message.id);
    emit("editBody", data.message);
  }
}

function menuAction(action: string) {
  const m = menu.value.message;
  hideMenu();
  switch (action) {
    case "edit":
      if (m) emit("editProperty", m);
      break;
    case "body":
      if (m) emit("editBody", m);
      break;
    case "send":
      if (m) emit("send", m);
      break;
    case "copy":
      if (m) emit("copy", m);
      break;
    case "delete":
      if (m) emit("remove", m.id);
      break;
    case "toggleAr":
      if (m) emit("toggleAutoReply", m.id, !m.autoReply);
      break;
    case "add":
      emit("add");
      break;
  }
}

function onDocClick() {
  hideMenu();
}

onMounted(() => document.addEventListener("click", onDocClick));
onUnmounted(() => document.removeEventListener("click", onDocClick));

</script>

<template>
  <div class="lib">
    <header class="lib-head">
      <UiPanelHeader :title="t('library.title')">
        <span class="ui-muted">{{ messages.length }}</span>
      </UiPanelHeader>
      <div class="tools">
        <el-input
          v-model="filter"
          size="small"
          clearable
          :placeholder="t('library.filter')"
        />
      </div>
      <div class="btns">
        <el-button size="small" class="import" @click="filePicker?.open()">
          {{ t("library.importSmd") }}
        </el-button>
        <el-button
          size="small"
          class="export"
          :disabled="messages.length === 0"
          @click="emit('exportSmd')"
        >
          {{ t("library.exportSmd") }}
        </el-button>
        <UiFilePicker
          ref="filePicker"
          accept=".smd,.xml,text/xml"
          @pick="(file: File) => emit('importSmd', file)"
        />
        <el-button
          size="small"
          :title="t('library.newMessage')"
          :aria-label="t('library.newMessage')"
          @click="emit('add')"
        >
          +
        </el-button>
      </div>
      <div v-if="source" class="ui-muted ui-ellipsis" :title="source">{{ source }}</div>
    </header>

    <div class="tree-wrap ui-tree" @contextmenu.prevent>
      <el-tree
        ref="treeRef"
        :data="treeData"
        node-key="id"
        :props="{ label: 'label', children: 'children' }"
        highlight-current
        :expand-on-click-node="false"
        @node-click="onNodeClick"
        @node-contextmenu="onTreeContext"
      >
        <template #default="{ data }">
          <div
            class="node"
            :class="[data.kind, { selected: data.message?.id === selectedId }]"
            @dblclick.stop="onNodeDblClick(data)"
            @contextmenu="onTreeContext($event, data)"
          >
            <template v-if="data.kind === 'message' && data.message">
              <DirectionMark :direction="data.message.direction" />
              <span class="m-sf ui-mono">{{ sxFy(data.message) }}</span>
              <span class="m-label ui-ellipsis" :title="data.label">
                {{ messageTitle(data.message) === sxFy(data.message) ? "" : messageTitle(data.message) }}
              </span>
              <span v-if="data.message.autoReply" class="ui-tag is-ok" :title="t('prop.autoReply')">AR</span>
              <span v-if="data.message.wait" class="ui-tag is-warn" :title="t('prop.wait')">W</span>
            </template>
            <template v-else>
              <span class="body-label ui-muted ui-mono ui-ellipsis" :title="data.label">{{ data.label }}</span>
            </template>
          </div>
        </template>
      </el-tree>
      <div v-if="treeData.length === 0" class="ui-empty">
        {{ messages.length === 0 ? t("library.emptyImport") : t("library.noMatch") }}
      </div>
    </div>

    <!-- Context menu / 右键菜单 -->
    <teleport to="body">
      <ul
        v-if="menu.visible"
        class="ui-menu"
        :style="{ left: menu.x + 'px', top: menu.y + 'px' }"
        @click.stop
      >
        <li
          :class="{ disabled: !menu.message }"
          @click="menu.message && menuAction('edit')"
        >
          {{ t("library.editProperty") }}
        </li>
        <li
          :class="{ disabled: !menu.message }"
          @click="menu.message && menuAction('body')"
        >
          {{ t("library.editBody") }}
        </li>
        <li class="sep" />
        <li
          :class="{ disabled: !menu.message || !canSend }"
          @click="menu.message && canSend && menuAction('send')"
        >
          {{ t("library.send") }}
        </li>
        <li
          :class="{ disabled: !menu.message }"
          @click="menu.message && menuAction('toggleAr')"
        >
          {{ menu.message?.autoReply ? t("library.disableAr") : t("library.enableAr") }}
        </li>
        <li class="sep" />
        <li
          :class="{ disabled: !menu.message }"
          @click="menu.message && menuAction('copy')"
        >
          {{ t("library.copy") }}
        </li>
        <li
          :class="{ disabled: !menu.message }"
          @click="menu.message && menuAction('delete')"
        >
          {{ t("library.delete") }}
        </li>
        <li class="sep" />
        <li @click="menuAction('add')">{{ t("library.newMessage") }}</li>
      </ul>
    </teleport>
  </div>
</template>

<style scoped>
.lib {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  background: var(--panel);
  border-right: 1px solid var(--border);
}

.lib-head {
  flex-shrink: 0;
  padding: var(--space-2);
  border-bottom: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.tools .el-input {
  width: 100%;
}

.btns {
  display: flex;
  gap: var(--space-2);
}

.btns .import,
.btns .export {
  flex: 1;
}

.tree-wrap {
  flex: 1;
  overflow: auto;
  padding: var(--space-1) 0;
}

.tree-wrap :deep(.el-tree-node__content) {
  height: auto;
  min-height: 26px;
  padding: 2px 0;
}

.node {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex: 1;
  min-width: 0;
  padding-right: var(--space-2);
  font-size: var(--text-sm);
  line-height: 1.35;
}

.m-sf {
  flex-shrink: 0;
  font-weight: 600;
}

.m-label {
  flex: 1;
}

</style>
