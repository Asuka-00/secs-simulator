<script setup lang="ts">
/**
 * Connection toolbar: protocol/role/mode/IP/port + timeouts + clock + fault tools.
 * 连接工具栏：协议/角色/模式/IP/端口 + 超时 + 时钟 + 异常测试工具。
 */
import { computed, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import { invoke } from "@tauri-apps/api/core";
import type { SessionConfig } from "../types/session";
import { formatEndpoint } from "../utils/appError";
import UiField from "../ui/UiField.vue";

const props = defineProps<{
  sessionId: string;
  config: SessionConfig;
  open: boolean;
  hsmsState: string;
  busy?: boolean;
}>();

const emit = defineEmits<{
  save: [config: SessionConfig];
  open: [config: SessionConfig];
  close: [];
  refreshLogs: [];
  persist: [];
}>();

const { t } = useI18n();
const draft = reactive<SessionConfig>({ ...props.config });
const advanced = ref(false);
const toolBusy = ref(false);
/** null until the lookup has answered. */
const lanIps = ref<string[] | null>(null);

watch(
  () => props.config,
  (c) => Object.assign(draft, c),
  { deep: true },
);

const isSecs1 = computed(() => draft.protocol === "secs1Tcp");
const isSelected = computed(() => props.open && props.hsmsState === "Selected");

const stateClass = computed(() => {
  if (isSelected.value) return "is-ok";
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
const peerAddresses = computed(() =>
  (lanIps.value ?? []).map((ip) => formatEndpoint(ip, draft.port)),
);

async function copyAddress(address: string) {
  try {
    await navigator.clipboard.writeText(address);
    ElMessage.success(t("conn.copied", { address }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

const s9Items = [
  { fn: 1, key: "conn.s9f1" },
  { fn: 3, key: "conn.s9f3" },
  { fn: 5, key: "conn.s9f5" },
  { fn: 7, key: "conn.s9f7" },
  { fn: 9, key: "conn.s9f9" },
  { fn: 11, key: "conn.s9f11" },
] as const;

async function onToolCommand(cmd: string) {
  if (toolBusy.value) return;
  if (cmd === "arDelay") {
    try {
      const res = await ElMessageBox.prompt(
        t("conn.arDelayPrompt"),
        t("conn.arDelayTitle"),
        {
          inputValue: String(draft.arDelayMs ?? 0),
          inputPattern: /^\d+$/,
          confirmButtonText: t("prop.ok"),
          cancelButtonText: t("prop.close"),
        },
      );
      const ms = Math.max(0, Number(res.value) || 0);
      await invoke("session_set_ar_delay", { id: props.sessionId, delayMs: ms });
      draft.arDelayMs = ms;
      emit("persist");
      ElMessage.success(t("conn.arDelaySaved", { ms }));
    } catch {
      /* cancelled */
    }
    return;
  }
  toolBusy.value = true;
  try {
    if (cmd === "linktest") {
      const ok = await invoke<boolean>("session_send_linktest", { id: props.sessionId });
      ElMessage[ok ? "success" : "warning"](ok ? t("conn.linktestOk") : t("conn.linktestFail"));
    } else if (cmd === "separate") {
      await invoke("session_send_separate", { id: props.sessionId });
      ElMessage.success(t("conn.separateSent"));
    } else if (cmd.startsWith("s9f")) {
      const fn = Number(cmd.slice(3));
      await invoke("session_send_s9", { id: props.sessionId, function: fn });
      ElMessage.success(t("conn.s9Sent", { fn }));
    }
    emit("refreshLogs");
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    toolBusy.value = false;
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
        {{ isSecs1 ? t("conn.secs1Tcp") : t("conn.hsmsSs") }} ·
        {{ draft.role === "host" ? t("conn.host") : t("conn.equipment") }} ·
        {{ draft.mode === "passive" ? t("conn.passive") : t("conn.active") }} ·
        {{ endpoint }} · ID {{ draft.sessionId }}
      </span>
      <span class="ui-status" :class="stateClass">{{ t("conn.open") }} · {{ hsmsState }}</span>
      <div class="actions">
        <el-dropdown trigger="click" @command="onToolCommand">
          <el-button size="small" :loading="toolBusy">
            {{ t("conn.tools") }}
          </el-button>
          <template #dropdown>
            <el-dropdown-menu>
              <template v-if="!isSecs1">
                <el-dropdown-item command="linktest" :disabled="!isSelected">
                  {{ t("conn.sendLinktest") }}
                </el-dropdown-item>
                <el-dropdown-item command="separate" :disabled="!isSelected">
                  {{ t("conn.sendSeparate") }}
                </el-dropdown-item>
              </template>
              <el-dropdown-item
                v-for="(item, idx) in s9Items"
                :key="item.fn"
                :divided="idx === 0 && !isSecs1"
                :command="`s9f${item.fn}`"
                :disabled="!isSelected"
              >
                {{ t("conn.sendS9", { fn: item.fn, reason: t(item.key) }) }}
              </el-dropdown-item>
              <el-dropdown-item divided command="arDelay">
                {{ t("conn.setArDelay") }}
              </el-dropdown-item>
            </el-dropdown-menu>
          </template>
        </el-dropdown>
        <el-button
          size="small"
          type="danger"
          :disabled="busy"
          :loading="busy"
          @click="emit('close')"
        >
          {{ t("conn.closeBtn") }}
        </el-button>
      </div>
    </div>

    <template v-else>
      <div class="ui-row is-wrap form">
        <UiField class="w-name" :label="t('conn.name')">
          <el-input v-model="draft.name" size="small" />
        </UiField>
        <UiField class="w-proto" :label="t('conn.protocol')">
          <el-select v-model="draft.protocol" size="small">
            <el-option :label="t('conn.hsmsSs')" value="hsmsSs" />
            <el-option :label="t('conn.secs1Tcp')" value="secs1Tcp" />
          </el-select>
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
      <template v-if="isSecs1">
        <UiField inline label="T1"><el-input-number v-model="draft.t1" size="small" :min="0.1" :step="0.1" /></UiField>
        <UiField inline label="T2"><el-input-number v-model="draft.t2" size="small" :min="0.2" /></UiField>
        <UiField inline label="T3"><el-input-number v-model="draft.t3" size="small" :min="0.1" /></UiField>
        <UiField inline label="T4"><el-input-number v-model="draft.t4" size="small" :min="1" /></UiField>
        <UiField inline :label="t('conn.retry')"><el-input-number v-model="draft.secs1Retry" size="small" :min="0" :max="20" /></UiField>
        <UiField inline :label="t('conn.master')"><el-switch v-model="draft.secs1Master" size="small" /></UiField>
        <UiField inline :label="t('conn.arDelay')"><el-input-number v-model="draft.arDelayMs" size="small" :min="0" :step="100" /></UiField>
        <UiField inline :label="t('conn.clock')">
          <el-select v-model="draft.clockType" size="small" class="w-clock">
            <el-option :label="t('conn.clockA16')" value="a16" />
            <el-option :label="t('conn.clockA12')" value="a12" />
          </el-select>
        </UiField>
      </template>
      <template v-else>
        <UiField inline label="T3"><el-input-number v-model="draft.t3" size="small" :min="0.1" /></UiField>
        <UiField inline label="T5"><el-input-number v-model="draft.t5" size="small" :min="0.1" /></UiField>
        <UiField inline label="T6"><el-input-number v-model="draft.t6" size="small" :min="0.1" /></UiField>
        <UiField inline label="T7"><el-input-number v-model="draft.t7" size="small" :min="0.1" /></UiField>
        <UiField inline label="T8"><el-input-number v-model="draft.t8" size="small" :min="0.1" /></UiField>
        <UiField inline :label="t('conn.arDelay')"><el-input-number v-model="draft.arDelayMs" size="small" :min="0" :step="100" /></UiField>
        <UiField inline :label="t('conn.clock')">
          <el-select v-model="draft.clockType" size="small" class="w-clock">
            <el-option :label="t('conn.clockA16')" value="a16" />
            <el-option :label="t('conn.clockA12')" value="a12" />
          </el-select>
        </UiField>
        <!-- the switch and its interval wrap together; keep last input-number paired with switch -->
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
      </template>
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
  max-width: 140px;
}

.w-name { width: 100px; }
.w-proto { width: 108px; }
.w-role { width: 92px; }
.w-ip { width: 120px; }
.w-sid { width: 112px; }
.w-clock { width: 116px; }

.actions {
  margin-left: auto;
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
}
</style>
