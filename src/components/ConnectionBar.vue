<script setup lang="ts">
/**
 * Connection toolbar: role/mode/IP/port + open/close.
 * 连接工具栏：角色/模式/IP/端口 + 打开/关闭。
 */
import { computed, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage } from "element-plus";
import { invoke } from "@tauri-apps/api/core";
import type { SessionConfig } from "../types/session";
import { formatEndpoint } from "../utils/appError";
import UiField from "../ui/UiField.vue";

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
/** null until the lookup has answered. */
const lanIps = ref<string[] | null>(null);

watch(
  () => props.config,
  (c) => Object.assign(draft, c),
  { deep: true },
);

const stateClass = computed(() => {
  if (props.open && props.hsmsState === "Selected") return "is-ok";
  if (props.open) return "is-wait";
  return "off";
});

function onSave() {
  emit("save", { ...draft });
}

function onOpen() {
  emit("open", { ...draft });
}

const endpoint = computed(() =>
  draft.mode === "passive" ? `:${draft.port}` : formatEndpoint(draft.ip, draft.port),
);

/** What an active peer would type to reach this passive session. */
const peerAddresses = computed(() => (lanIps.value ?? []).map((ip) => formatEndpoint(ip, draft.port)));

async function copyAddress(address: string) {
  try {
    await navigator.clipboard.writeText(address);
    ElMessage.success(t("conn.copied", { address }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

onMounted(async () => {
  try {
    lanIps.value = await invoke<string[]>("app_local_ipv4");
  } catch {
    lanIps.value = [];
  }
});
</script>

<template>
  <div class="conn">
    <div v-if="open" class="ui-row live">
      <strong class="live-name ui-ellipsis" :title="draft.name">{{ draft.name }}</strong>
      <span class="ui-muted">
        {{ draft.role === "host" ? t("conn.host") : t("conn.equipment") }} ·
        {{ draft.mode === "passive" ? t("conn.passive") : t("conn.active") }} ·
        {{ endpoint }} · ID {{ draft.sessionId }}
      </span>
      <span class="ui-status" :class="stateClass">{{ t("conn.open") }} · {{ hsmsState }}</span>
      <div class="actions">
        <el-button size="small" type="danger" :disabled="busy" :loading="busy" @click="emit('close')">
          {{ t("conn.closeBtn") }}
        </el-button>
      </div>
    </div>

    <template v-else>
      <div class="ui-row is-wrap form">
        <UiField class="w-name" :label="t('conn.name')">
          <el-input v-model="draft.name" size="small" />
        </UiField>
        <UiField class="w-role" :label="t('conn.role')">
          <el-select v-model="draft.role" size="small">
            <el-option :label="t('conn.equipment')" value="equipment" />
            <el-option :label="t('conn.host')" value="host" />
          </el-select>
        </UiField>
        <UiField class="w-role" :label="t('conn.mode')">
          <el-select v-model="draft.mode" size="small">
            <el-option :label="t('conn.passive')" value="passive" />
            <el-option :label="t('conn.active')" value="active" />
          </el-select>
        </UiField>
        <!-- a passive session listens on every interface, so there is nothing to fill in -->
        <UiField v-if="draft.mode === 'active'" class="w-ip" :label="t('conn.peerIp')">
          <el-input v-model="draft.ip" size="small" />
        </UiField>
        <UiField class="w-role" :label="t('conn.port')">
          <el-input-number v-model="draft.port" size="small" :min="1" :max="65535" controls-position="right" />
        </UiField>
        <UiField class="w-sid" :label="t('conn.sessionId')">
          <el-input-number v-model="draft.sessionId" size="small" :min="0" :max="32767" controls-position="right" />
        </UiField>
        <div class="actions">
          <span class="ui-status" :class="stateClass">{{ t("conn.closed") }} · {{ hsmsState }}</span>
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
    </template>

    <div v-if="draft.mode === 'passive' && lanIps" class="peers ui-row is-wrap">
      <span v-if="!peerAddresses.length" class="ui-muted">{{ t("conn.noLanIp") }}</span>
      <template v-else>
        <span class="ui-muted">{{ t("conn.peerConnect") }}</span>
        <span v-for="address in peerAddresses" :key="address" class="peer">
          <code class="ui-mono">{{ address }}</code>
          <el-button
            size="small"
            text
            :aria-label="t('conn.copyAddress', { address })"
            @click="copyAddress(address)"
          >
            {{ t("conn.copy") }}
          </el-button>
        </span>
      </template>
    </div>
    <div v-if="!open && advanced" class="ui-row is-wrap more">
      <UiField inline label="T3"><el-input-number v-model="draft.t3" size="small" :min="0.1" /></UiField>
      <UiField inline label="T5"><el-input-number v-model="draft.t5" size="small" :min="0.1" /></UiField>
      <UiField inline label="T6"><el-input-number v-model="draft.t6" size="small" :min="0.1" /></UiField>
      <UiField inline label="T7"><el-input-number v-model="draft.t7" size="small" :min="0.1" /></UiField>
      <!-- the switch and its interval wrap together -->
      <span class="linktest">
        <UiField inline :label="t('conn.linktest')">
          <el-switch v-model="draft.linktestEnabled" size="small" />
        </UiField>
        <el-input-number
          v-model="draft.linktestSeconds"
          size="small"
          :min="1"
          :disabled="!draft.linktestEnabled"
          :aria-label="t('conn.linktest')"
        />
      </span>
    </div>
  </div>
</template>

<style scoped>
.conn {
  flex-shrink: 0;
  padding: var(--space-2) var(--space-3);
  border-bottom: 1px solid var(--border);
  background: var(--panel);
}

.more {
  margin-top: var(--space-2);
  padding-top: var(--space-2);
  border-top: 1px dashed var(--border);
}

.linktest {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
}

.peers {
  margin-top: var(--space-1);
}

.peer {
  display: inline-flex;
  align-items: center;
  gap: var(--space-1);
  font-size: var(--text-sm);
}

.form {
  align-items: flex-end;
}

.live {
  flex-wrap: nowrap;
}

.live > * {
  flex-shrink: 0;
}

.live-name {
  max-width: 160px;
}

.w-name { width: 108px; }
.w-role { width: 98px; }
.w-ip { width: 128px; }
.w-sid { width: 116px; }

.actions {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
}
</style>
