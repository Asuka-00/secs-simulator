<script setup lang="ts">
/**
 * Connection toolbar: role/mode/IP/port + open/close.
 * 连接工具栏：角色/模式/IP/端口 + 打开/关闭。
 */
import { computed, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { invoke } from "@tauri-apps/api/core";
import type { SessionConfig } from "../types/session";
import { formatEndpoint } from "../utils/appError";

const props = defineProps<{
  config: SessionConfig;
  open: boolean;
  hsmsState: string;
  busy?: boolean;
}>();

const emit = defineEmits<{
  save: [config: SessionConfig];
  open: [config: SessionConfig];
  close: [];
}>();

const { t } = useI18n();
const draft = reactive<SessionConfig>({ ...props.config });
const advanced = ref(false);
const lanIp = ref("");

watch(
  () => props.config,
  (c) => Object.assign(draft, c),
  { deep: true },
);

const stateClass = computed(() => {
  if (props.open && props.hsmsState === "Selected") return "ok";
  if (props.open) return "wait";
  return "off";
});

function onSave() {
  emit("save", { ...draft });
}

function onOpen() {
  emit("open", { ...draft });
}

const ipHint = computed(() => {
  const ip = lanIp.value || t("conn.lanIpUnknown");
  return draft.mode === "passive" ? t("conn.passiveIpHint", { ip }) : t("conn.activeIpHint");
});

const endpoint = computed(() =>
  draft.mode === "passive" ? `:${draft.port}` : formatEndpoint(draft.ip, draft.port),
);

const activeIsLoopback = computed(() => {
  const ip = draft.ip.trim().toLowerCase();
  return (
    draft.mode === "active" &&
    (ip === "127.0.0.1" || ip === "localhost" || ip === "::1")
  );
});

onMounted(async () => {
  try {
    lanIp.value = await invoke<string>("app_local_ipv4");
  } catch {
    /* ignore */
  }
});
</script>

<template>
  <div class="conn">
    <div v-if="open" class="row live">
      <strong class="live-name" :title="draft.name">{{ draft.name }}</strong>
      <span class="summary" :title="ipHint">
        {{ draft.role === "host" ? t("conn.host") : t("conn.equipment") }} ·
        {{ draft.mode === "passive" ? t("conn.passive") : t("conn.active") }} ·
        {{ endpoint }} · ID {{ draft.sessionId }}
      </span>
      <span class="status" :class="stateClass">{{ t("conn.open") }} · {{ hsmsState }}</span>
      <span v-if="draft.mode === 'passive'" class="summary live-hint">{{ ipHint }}</span>
      <div class="actions">
        <el-button size="small" type="danger" :disabled="busy" :loading="busy" @click="emit('close')">
          {{ t("conn.closeBtn") }}
        </el-button>
      </div>
    </div>

    <template v-else>
      <div class="row form">
        <label class="field w-name">
          {{ t("conn.name") }}
          <el-input v-model="draft.name" size="small" />
        </label>
        <label class="field w-role">
          {{ t("conn.role") }}
          <el-select v-model="draft.role" size="small">
            <el-option :label="t('conn.equipment')" value="equipment" />
            <el-option :label="t('conn.host')" value="host" />
          </el-select>
        </label>
        <label class="field w-role">
          {{ t("conn.mode") }}
          <el-select v-model="draft.mode" size="small">
            <el-option :label="t('conn.passive')" value="passive" />
            <el-option :label="t('conn.active')" value="active" />
          </el-select>
        </label>
        <label class="field w-ip">
          {{ t("conn.ip") }}
          <el-input v-model="draft.ip" size="small" :title="ipHint" />
        </label>
        <label class="field w-role">
          {{ t("conn.port") }}
          <el-input-number v-model="draft.port" size="small" :min="1" :max="65535" controls-position="right" />
        </label>
        <label class="field w-sid">
          {{ t("conn.sessionId") }}
          <el-input-number v-model="draft.sessionId" size="small" :min="0" :max="32767" controls-position="right" />
        </label>
        <div class="actions">
          <span class="status" :class="stateClass">{{ t("conn.closed") }} · {{ hsmsState }}</span>
          <el-button size="small" :disabled="busy" @click="advanced = !advanced">
            {{ advanced ? t("conn.less") : t("conn.more") }}
          </el-button>
          <el-button size="small" :disabled="busy" @click="onSave">
            {{ t("conn.apply") }}
          </el-button>
          <el-button size="small" type="primary" :disabled="busy" :loading="busy" @click="onOpen">
            {{ t("conn.openBtn") }}
          </el-button>
        </div>
      </div>
      <p class="ip-hint">{{ ipHint }}</p>
    </template>

    <p v-if="activeIsLoopback && hsmsState !== 'Selected'" class="ip-warn">
      {{ t("conn.activeLoopbackWarn") }}
    </p>
    <div v-if="!open && advanced" class="row more">
      <label>T3 <el-input-number v-model="draft.t3" size="small" :min="0.1" /></label>
      <label>T5 <el-input-number v-model="draft.t5" size="small" :min="0.1" /></label>
      <label>T6 <el-input-number v-model="draft.t6" size="small" :min="0.1" /></label>
      <label>T7 <el-input-number v-model="draft.t7" size="small" :min="0.1" /></label>
      <label>
        {{ t("conn.linktest") }}
        <el-switch v-model="draft.linktestEnabled" size="small" />
      </label>
      <el-input-number
        v-model="draft.linktestSeconds"
        size="small"
        :min="1"
        :disabled="!draft.linktestEnabled"
      />
    </div>
  </div>
</template>

<style scoped>
.conn {
  flex-shrink: 0;
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  background: var(--panel);
}

.row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.more {
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px dashed var(--border);
}

.more label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--muted);
  font-size: 12px;
}

.ip-hint {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}

.ip-warn {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--danger);
}

.form {
  align-items: flex-end;
}

.field {
  white-space: nowrap;
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: var(--muted);
  font-size: 12px;
}

.field .el-input-number {
  width: 100%;
}

.live {
  flex-wrap: nowrap;
}

.live > * {
  flex-shrink: 0;
}

.live-name {
  max-width: 160px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.live > .live-hint {
  flex-shrink: 1;
  min-width: 0;
}

.summary {
  color: var(--muted);
  font-size: 12px;
}

.w-name { width: 108px; }
.w-role { width: 98px; }
.w-ip { width: 128px; }
.w-sid { width: 116px; }

.status {
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--status-off-bg);
  color: var(--status-off-fg);
}

.status.ok {
  background: var(--status-ok-bg);
  color: var(--status-ok-fg);
}

.status.wait {
  background: var(--status-wait-bg);
  color: var(--status-wait-fg);
}

.actions {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.actions .el-button + .el-button {
  margin-left: 0;
}
</style>
