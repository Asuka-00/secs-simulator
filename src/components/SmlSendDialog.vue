<script setup lang="ts">
/**
 * Send a message typed or pasted as SML, outside the message library.
 * 手写或粘贴 SML 直接发送（不经过消息库）。
 */
import { ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { invoke } from "@tauri-apps/api/core";
import UiDialogTitle from "../ui/UiDialogTitle.vue";

const props = defineProps<{
  modelValue: boolean;
  sessionId: string;
  canSend: boolean;
  prefill?: { text: string; seq: number } | null;
}>();
const emit = defineEmits<{ "update:modelValue": [open: boolean] }>();

const { t } = useI18n();

// kept while the dialog is closed, so a message can be adjusted and sent again
const sml = ref("");
const parsed = ref<{ summary: string; wbit: boolean } | null>(null);
const error = ref("");
const sending = ref(false);

let timer: ReturnType<typeof setTimeout> | null = null;

watch(
  () => props.prefill?.seq,
  () => {
    if (props.prefill?.text) {
      sml.value = props.prefill.text;
    }
  },
);

watch(sml, (text) => {
  // nothing may be sent until this exact text has been checked
  parsed.value = null;
  error.value = "";
  if (timer) clearTimeout(timer);
  if (!text.trim()) return;
  timer = setTimeout(async () => {
    try {
      const result = await invoke<{ summary: string; wbit: boolean }>("sml_parse", { text });
      if (text === sml.value) parsed.value = result;
    } catch (e) {
      if (text === sml.value) error.value = String(e);
    }
  }, 200);
});

async function send() {
  if (!parsed.value || !props.canSend || sending.value) return;
  sending.value = true;
  try {
    const { summary } = await invoke<{ summary: string }>("session_send_sml", {
      id: props.sessionId,
      sml: sml.value,
    });
    ElMessage.success(t("sml.sent", { summary }));
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    sending.value = false;
  }
}
</script>

<template>
  <el-dialog
    :title="t('sml.title')"
    :model-value="modelValue"
    width="560px"
    append-to-body
    :close-on-click-modal="false"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <UiDialogTitle :title="t('sml.title')" :sub="t('sml.sub')" />
    </template>

    <div class="ui-stack">
      <el-input
        v-model="sml"
        type="textarea"
        :rows="10"
        resize="none"
        spellcheck="false"
        :aria-label="t('sml.title')"
        :placeholder="'S2F41 W\n<L\n  <A &quot;START&quot;>\n  <L>\n>.'"
        @keydown.meta.enter="send"
        @keydown.ctrl.enter="send"
      />
      <div role="status">
        <span v-if="error" class="ui-danger-text">{{ error }}</span>
        <span v-else-if="parsed" class="ui-muted">
          {{ t(parsed.wbit ? "sml.readyReply" : "sml.ready", { summary: parsed.summary }) }}
        </span>
        <span v-else class="ui-muted">{{ t("sml.hint") }}</span>
      </div>
      <div v-if="!canSend" class="ui-muted">{{ t("sml.notSelected") }}</div>
    </div>

    <template #footer>
      <el-button size="small" @click="emit('update:modelValue', false)">{{ t("sml.close") }}</el-button>
      <el-button
        size="small"
        type="primary"
        :disabled="!parsed || !canSend"
        :loading="sending"
        @click="send"
      >
        {{ t("sml.send") }}
      </el-button>
    </template>
  </el-dialog>
</template>
