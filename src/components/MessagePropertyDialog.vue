<script setup lang="ts">
/**
 * SECS message property dialog (Name / SxFy / Wait / AR / Direction).
 * SECS 消息属性弹窗（名称 / SxFy / Wait / 自动应答 / 方向）。
 */
import { computed, reactive, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { PrefabMessage } from "../types/session";
import { sxFy } from "../types/session";
import { isHostToEquip, messageLeafLabel } from "../utils/messageTree";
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

const draft = reactive({
  id: "",
  messageName: "",
  description: "",
  pairName: "",
  stream: 1,
  function: 1,
  direction: "H->E",
  wait: true,
  autoReply: false,
  noLogging: false,
  bodySml: "",
  bodyTree: [] as PrefabMessage["bodyTree"],
});

watch(
  () => [props.modelValue, props.message] as const,
  ([open, m]) => {
    if (open && m) Object.assign(draft, m);
  },
  { immediate: true },
);

const title = computed(() => {
  if (!props.message) return t("prop.title");
  return messageLeafLabel({ ...draft } as PrefabMessage);
});

const dirHost = computed({
  get: () => isHostToEquip(draft.direction),
  set: (v: boolean) => {
    draft.direction = v ? "H->E" : "H<-E";
  },
});

function close() {
  emit("update:modelValue", false);
}

function onOk() {
  const msg: PrefabMessage = {
    id: draft.id,
    messageName: draft.messageName,
    description: draft.description,
    pairName: draft.pairName || sxFy(draft),
    stream: Number(draft.stream),
    function: Number(draft.function),
    direction: draft.direction,
    wait: draft.wait,
    autoReply: draft.autoReply,
    noLogging: draft.noLogging,
    bodySml: draft.bodySml,
    bodyTree: draft.bodyTree,
  };
  emit("save", msg);
  close();
}
</script>

<template>
  <el-dialog
    :title="t('prop.title')"
    :model-value="modelValue"
    width="420px"
    class="prop-dialog"
    append-to-body
    destroy-on-close
    :close-on-click-modal="false"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <UiDialogTitle :title="t('prop.title')" :sub="title" />
    </template>

    <div class="form ui-stack">
      <UiField :label="t('prop.name')">
        <el-input v-model="draft.messageName" size="small" />
      </UiField>
      <UiField :label="t('prop.description')">
        <el-input v-model="draft.description" size="small" />
      </UiField>
      <div class="two">
        <UiField :label="t('prop.stream')">
          <el-input-number v-model="draft.stream" size="small" :min="0" :max="127" controls-position="right" />
        </UiField>
        <UiField :label="t('prop.function')">
          <el-input-number v-model="draft.function" size="small" :min="0" :max="255" controls-position="right" />
        </UiField>
      </div>
      <UiField :label="t('prop.pair')">
        <el-input v-model="draft.pairName" size="small" placeholder="S2F5" />
      </UiField>

      <div class="ui-row is-wrap">
        <el-checkbox v-model="draft.wait">{{ t("prop.wait") }}</el-checkbox>
        <el-checkbox v-model="draft.autoReply">{{ t("prop.autoReply") }}</el-checkbox>
        <el-checkbox v-model="draft.noLogging">{{ t("prop.noLogging") }}</el-checkbox>
      </div>

      <div class="dirs">
        <el-radio-group v-model="dirHost" size="small">
          <el-radio :value="true">{{ t("prop.hostToEqp") }}</el-radio>
          <el-radio :value="false">{{ t("prop.eqpToHost") }}</el-radio>
        </el-radio-group>
      </div>
    </div>

    <template #footer>
      <el-button size="small" @click="close">{{ t("prop.close") }}</el-button>
      <el-button size="small" type="primary" @click="onOk">{{ t("prop.ok") }}</el-button>
    </template>
  </el-dialog>
</template>

<style scoped>
.form {
  gap: var(--space-3);
}

.two {
  display: flex;
  gap: var(--space-4);
}

.two > * {
  flex: 1;
}
</style>
