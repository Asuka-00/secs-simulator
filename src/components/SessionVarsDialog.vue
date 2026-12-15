<script setup lang="ts">
/**
 * Session KV variable editor (persisted per session, mutated live by flows).
 * 会话变量编辑器（按会话持久化，流程运行时同步更新）。
 */
import { ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { useSessionStore } from "../stores/session";
import UiDialogTitle from "../ui/UiDialogTitle.vue";

const props = defineProps<{
  modelValue: boolean;
  sessionId: string;
}>();

const emit = defineEmits<{
  "update:modelValue": [open: boolean];
  persist: [];
}>();

const { t } = useI18n();
const store = useSessionStore();
const rows = ref<{ key: string; value: string }[]>([]);
const saving = ref(false);

function syncFromStore() {
  const vars = store.varsBySession[props.sessionId] ?? {};
  rows.value = Object.entries(vars)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([key, value]) => ({ key, value }));
}

watch(
  () => [props.modelValue, props.sessionId] as const,
  async ([open, id]) => {
    if (!open || !id) return;
    try {
      await store.loadVars(id);
    } catch {
      /* keep cached */
    }
    syncFromStore();
  },
);

function addRow() {
  rows.value = [...rows.value, { key: "", value: "" }];
}

function removeRow(index: number) {
  rows.value = rows.value.filter((_, i) => i !== index);
}

function clearAll() {
  rows.value = [];
}

async function save() {
  saving.value = true;
  try {
    const next: Record<string, string> = {};
    for (const r of rows.value) {
      const k = r.key.trim();
      if (k) next[k] = r.value;
    }
    await store.saveVars(props.sessionId, next);
    emit("persist");
    ElMessage.success(t("flow.varsSaved"));
    emit("update:modelValue", false);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <el-dialog
    :title="t('flow.varsTitle')"
    :model-value="modelValue"
    width="520px"
    append-to-body
    :close-on-click-modal="false"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <UiDialogTitle :title="t('flow.varsTitle')" :sub="t('flow.varsSub')" />
    </template>

    <div class="ui-stack">
      <div v-if="rows.length === 0" class="ui-empty">{{ t("flow.varsEmpty") }}</div>
      <div v-else class="var-list ui-stack">
        <div v-for="(r, i) in rows" :key="i" class="ui-row">
          <el-input
            v-model="r.key"
            size="small"
            class="k-in"
            :aria-label="t('flow.varName')"
            :placeholder="t('flow.varNamePh')"
          />
          <el-input
            v-model="r.value"
            size="small"
            class="v-in"
            :aria-label="t('flow.value')"
            :placeholder="t('flow.value')"
          />
          <el-button
            size="small"
            text
            type="danger"
            :aria-label="t('body.delete')"
            @click="removeRow(i)"
          >
            ×
          </el-button>
        </div>
      </div>

      <div class="ui-row">
        <el-button size="small" @click="addRow">{{ t("flow.varsAdd") }}</el-button>
        <el-button v-if="rows.length > 0" size="small" text type="danger" @click="clearAll">
          {{ t("flow.varsClear") }}
        </el-button>
      </div>
    </div>

    <template #footer>
      <el-button size="small" @click="emit('update:modelValue', false)">{{ t("prop.close") }}</el-button>
      <el-button size="small" type="primary" :loading="saving" @click="save">
        {{ t("prop.ok") }}
      </el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.var-list {
  max-height: 280px;
  overflow: auto;
}

.k-in {
  width: 170px;
  flex-shrink: 0;
}

.v-in {
  flex: 1;
}
</style>
