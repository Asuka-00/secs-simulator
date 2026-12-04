<script setup lang="ts">
/**
 * Tree editor for SECS-II body (ItemName + values).
 * SECS-II 正文树形编辑器（ItemName + 值）。
 */
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { BodyItem, PrefabMessage } from "../types/session";
import { sxFy } from "../types/session";
import {
  ITEM_TYPES,
  addChild,
  bodyItemLabel,
  bodyTreeToSml,
  ensureBodyTree,
  newLeaf,
  newList,
  removeNode,
} from "../utils/secsBody";
import UiDialogTitle from "../ui/UiDialogTitle.vue";
import UiField from "../ui/UiField.vue";

const props = defineProps<{
  modelValue: boolean;
  message: PrefabMessage | null;
}>();

const emit = defineEmits<{
  "update:modelValue": [v: boolean];
  save: [message: PrefabMessage];
}>();

const { t } = useI18n();
const roots = ref<BodyItem[]>([]);
const selectedId = ref<string | null>(null);
const showSml = ref(false);
const expanded = ref<string[]>([]);

const selected = computed(() => {
  if (!selectedId.value) return null;
  return findById(roots.value, selectedId.value);
});

const treeData = computed(() => roots.value.map(toElNode));

function toElNode(n: BodyItem): {
  id: string;
  label: string;
  item: BodyItem;
  children?: ReturnType<typeof toElNode>[];
} {
  return {
    id: n.id,
    label: bodyItemLabel(n),
    item: n,
    children: (n.children ?? []).map(toElNode),
  };
}

function findById(items: BodyItem[], id: string): BodyItem | null {
  for (const n of items) {
    if (n.id === id) return n;
    const c = findById(n.children ?? [], id);
    if (c) return c;
  }
  return null;
}

function collectIds(items: BodyItem[], out: string[] = [], depth = 0): string[] {
  for (const n of items) {
    if (depth < 3) out.push(n.id);
    if (n.children?.length) collectIds(n.children, out, depth + 1);
  }
  return out;
}

watch(
  () => [props.modelValue, props.message] as const,
  ([open, m]) => {
    if (open && m) {
      roots.value = ensureBodyTree(m.bodyTree, m.bodySml ?? "");
      expanded.value = collectIds(roots.value);
      selectedId.value = roots.value[0]?.id ?? null;
      showSml.value = false;
    }
  },
  { immediate: true },
);

function onNodeClick(data: { id: string }) {
  selectedId.value = data.id;
}

function onAddRoot() {
  roots.value = [...roots.value, newList("ROOT", [])];
  selectedId.value = roots.value[roots.value.length - 1].id;
}

function onAddChild() {
  const parentId = selectedId.value;
  const parent = parentId ? findById(roots.value, parentId) : null;
  if (parent && parent.type.toUpperCase() === "L") {
    roots.value = addChild(roots.value, parentId, newLeaf("U2", "", "0"));
    expanded.value = [...new Set([...expanded.value, parentId!])];
  } else if (!parentId) {
    onAddRoot();
  } else {
    // Add sibling under same parent by converting selection path: append under list root
    roots.value = addChild(roots.value, null, newLeaf("U2", "", "0"));
  }
  // re-select last added is hard; keep parent selected
}

function onAddListChild() {
  const parentId = selectedId.value;
  const parent = parentId ? findById(roots.value, parentId) : null;
  if (parent && parent.type.toUpperCase() === "L") {
    roots.value = addChild(roots.value, parentId, newList("", []));
    expanded.value = [...new Set([...expanded.value, parentId!])];
  } else {
    roots.value = [...roots.value, newList("", [])];
  }
}

function onDelete() {
  if (!selectedId.value) return;
  const id = selectedId.value;
  roots.value = removeNode(roots.value, id);
  selectedId.value = roots.value[0]?.id ?? null;
}

function onTypeChange() {
  // force tree label refresh
  roots.value = JSON.parse(JSON.stringify(roots.value));
}

function close() {
  emit("update:modelValue", false);
}

function onOk() {
  if (!props.message) return;
  const bodyTree = JSON.parse(JSON.stringify(roots.value)) as BodyItem[];
  const bodySml = bodyTreeToSml(bodyTree);
  emit("save", {
    ...props.message,
    bodyTree,
    bodySml,
  });
  close();
}

const smlPreview = computed(() => bodyTreeToSml(roots.value));
</script>

<template>
  <el-dialog
    :title="t('body.title')"
    :model-value="modelValue"
    width="720px"
    class="body-dlg"
    append-to-body
    destroy-on-close
    :close-on-click-modal="false"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <UiDialogTitle
        :title="t('body.title')"
        :sub="message ? `${sxFy(message)} · ${message.messageName}` : undefined"
      />
    </template>

    <div class="toolbar ui-row is-wrap">
      <el-button size="small" @click="onAddRoot">{{ t("body.addRootL") }}</el-button>
      <el-button size="small" @click="onAddListChild">{{ t("body.addChildL") }}</el-button>
      <el-button size="small" @click="onAddChild">{{ t("body.addChildLeaf") }}</el-button>
      <el-button size="small" type="danger" plain :disabled="!selectedId" @click="onDelete">
        {{ t("body.delete") }}
      </el-button>
      <el-button size="small" text @click="showSml = !showSml">
        {{ showSml ? t("body.hideSml") : t("body.showSml") }}
      </el-button>
    </div>

    <div class="workspace">
      <div class="tree-pane ui-tree">
        <el-tree
          v-if="treeData.length"
          :data="treeData"
          node-key="id"
          highlight-current
          :expand-on-click-node="false"
          :default-expanded-keys="expanded"
          :current-node-key="selectedId ?? undefined"
          @node-click="onNodeClick"
        >
          <template #default="{ data }">
            <span class="tree-label ui-mono" :class="{ list: data.item.type === 'L' }">
              <span class="ty">{{ data.item.type }}</span>
              <span class="ui-ellipsis" :title="data.label">{{ data.label }}</span>
            </span>
          </template>
        </el-tree>
        <div v-else class="ui-empty">{{ t("body.emptyTree") }}</div>
      </div>

      <div class="edit-pane ui-stack">
        <template v-if="selected">
          <UiField :label="t('body.type')">
            <el-select v-model="selected.type" size="small" @change="onTypeChange">
              <el-option v-for="ty in ITEM_TYPES" :key="ty" :label="ty" :value="ty" />
            </el-select>
          </UiField>
          <UiField :label="t('body.itemName')">
            <el-input v-model="selected.name" size="small" :placeholder="t('body.namePlaceholder')" @input="onTypeChange" />
          </UiField>
          <UiField v-if="selected.type.toUpperCase() !== 'L'" :label="t('body.value')">
            <el-input
              v-model="selected.value"
              size="small"
              type="textarea"
              :rows="3"
              :placeholder="selected.type === 'A' ? t('body.phAscii') : t('body.phNum')"
              @input="onTypeChange"
            />
          </UiField>
          <div v-else class="ui-muted">
            {{ t("body.listHint", { count: selected.children?.length ?? 0 }) }}
          </div>
          <div class="ui-muted">{{ t("body.label") }}</div>
          <code class="preview">{{ bodyItemLabel(selected) }}</code>
        </template>
        <div v-else class="ui-empty">{{ t("body.selectNode") }}</div>
      </div>
    </div>

    <div v-if="showSml" class="sml-box">
      <div class="sml-title ui-muted">{{ t("body.smlAuto") }}</div>
      <pre class="ui-code">{{ smlPreview || t("body.empty") }}</pre>
    </div>

    <template #footer>
      <el-button size="small" @click="close">{{ t("body.close") }}</el-button>
      <el-button size="small" type="primary" @click="onOk">{{ t("body.ok") }}</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.toolbar {
  margin-bottom: var(--space-3);
}
.workspace {
  display: grid;
  grid-template-columns: 1fr 240px;
  gap: var(--space-3);
  min-height: 320px;
  max-height: 420px;
}
.tree-pane {
  border: 1px solid var(--border);
  overflow: auto;
  background: var(--tree-bg);
  padding: var(--space-2) 0;
}
.tree-label {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  font-size: var(--text-sm);
  font-family: var(--font-mono);
  min-width: 0;
}
.tree-label .ty {
  color: var(--sf-color);
  font-weight: 600;
  min-width: 28px;
}
.tree-label.list .ty {
  color: var(--list-ty-color);
}
.edit-pane {
  border: 1px solid var(--border);
  padding: var(--space-2);
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  background: var(--panel);
  overflow: auto;
}
.preview {
  font-size: var(--text-sm);
  color: var(--sf-color);
  word-break: break-all;
}
.sml-box {
  margin-top: var(--space-2);
  border: 1px solid var(--border);
  padding: var(--space-2);
  background: var(--code-bg);
}
.sml-title {
  margin-bottom: var(--space-1);
}
.sml-box pre {
  max-height: 120px;
  overflow: auto;
}
</style>
