<script setup lang="ts">
/**
 * Shell: session list + header + active SessionView.
 * 外壳：会话列表 + 顶栏 + 当前 SessionView。
 */
import { computed, onMounted, onUnmounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import { ElMessage, ElMessageBox } from "element-plus";
import zhCn from "element-plus/es/locale/lang/zh-cn";
import en from "element-plus/es/locale/lang/en";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useSessionStore } from "./stores/session";
import SessionView from "./components/SessionView.vue";
import {
  DEFAULT_HSMS_PORT,
  type SessionConfig,
  type SessionEvent,
} from "./types/session";
import { setAppLocale, type AppLocale } from "./i18n";
import {
  getAppTheme,
  setAppTheme,
  type AppTheme,
} from "./theme";
import { checkAppUpdate } from "./utils/updater";
import { formatEndpoint, parseAppError } from "./utils/appError";
import UiPanelHeader from "./ui/UiPanelHeader.vue";
import UiFilePicker from "./ui/UiFilePicker.vue";

const { t, locale } = useI18n();
const store = useSessionStore();
const appVersion = ref("");
const updateBusy = ref(false);
let unlistenError: UnlistenFn | null = null;
const recentlyShownErrors = new Map<string, number>();

function isUserCancel(e: unknown): boolean {
  return e === "cancel" || (typeof e === "object" && e !== null && "action" in e && (e as { action: string }).action === "cancel");
}

function showError(error: unknown, sessionId?: string) {
  const parsed = parseAppError(error);
  const key =
    parsed.code === "hsmsPortInUse"
      ? `${sessionId ?? ""}:${parsed.code}:${parsed.address}:${parsed.port}`
      : `${sessionId ?? ""}:${parsed.raw}`;
  const now = Date.now();
  const previous = recentlyShownErrors.get(key);
  if (previous !== undefined && now - previous < 1000) return;
  recentlyShownErrors.set(key, now);

  if (
    parsed.code === "hsmsPortInUse" &&
    parsed.address &&
    parsed.port !== undefined &&
    parsed.suggestedPort !== undefined
  ) {
    void ElMessageBox.alert(
      t("errors.portInUseBody", {
        endpoint: formatEndpoint(parsed.address, parsed.port),
        port: parsed.port,
        suggestedPort: parsed.suggestedPort,
      }),
      t("errors.portInUseTitle"),
      {
        type: "error",
        confirmButtonText: t("errors.confirm"),
        closeOnClickModal: false,
      },
    ).catch(() => {
      /* alert dismissed / 弹窗已关闭 */
    });
    return;
  }

  if (parsed.code === "hsmsPeerUnspecified") {
    ElMessage.error(t("errors.peerUnspecified"));
    return;
  }

  const prefix = sessionId ? `[${sessionId.slice(0, 8)}] ` : "";
  ElMessage.error(`${prefix}${parsed.raw}`);
}

async function runUpdateCheck(silent: boolean) {
  if (updateBusy.value) return;
  updateBusy.value = true;
  try {
    const result = await checkAppUpdate();
    if (result.kind === "none") {
      if (!silent) ElMessage.info(t("app.updateNone"));
      return;
    }
    await ElMessageBox.confirm(
      t("app.updateBody", {
        version: result.version,
        notes: result.notes || t("app.updateNoNotes"),
      }),
      t("app.updateTitle"),
      { type: "info", confirmButtonText: t("app.updateNow") },
    );
    await result.install();
  } catch (e) {
    if (isUserCancel(e)) return;
    if (!silent) ElMessage.error(t("app.updateFailed", { error: String(e) }));
  } finally {
    updateBusy.value = false;
  }
}

function showAbout() {
  void ElMessageBox.alert(
    t("app.aboutBody", { version: appVersion.value || "-" }),
    t("app.aboutTitle"),
    { confirmButtonText: t("errors.confirm") },
  ).catch(() => {
    /* dismissed / 弹窗已关闭 */
  });
}

const localeModel = computed({
  get: () => locale.value as AppLocale,
  set: (v: AppLocale) => setAppLocale(v),
});

const themeModel = ref<AppTheme>(getAppTheme());

function onThemeChange(v: AppTheme) {
  setAppTheme(v);
  themeModel.value = v;
}

const epLocale = computed(() => (locale.value === "zh-CN" ? zhCn : en));

onMounted(async () => {
  try {
    await store.startEventListen();
    unlistenError = await listen<SessionEvent>("session-event", (e) => {
      if (e.payload.type === "error" && e.payload.message) {
        showError(e.payload.message, e.payload.sessionId);
      } else if (e.payload.type === "send_done" && e.payload.message) {
        ElMessage.success(`[${e.payload.sessionId.slice(0, 8)}] ${e.payload.message}`);
      }
    });
    void showLoadNotice().catch(() => {});
    try {
      appVersion.value = await getVersion();
    } catch {
      /* web preview has no tauri app version */
    }
    if (!import.meta.env.DEV) {
      void runUpdateCheck(true);
    }
    await store.refreshList();
    if (store.sessions.length === 0) {
      await store.createSession({
        name: "Equip",
        role: "equipment",
        mode: "passive",
        port: DEFAULT_HSMS_PORT,
        sessionId: 10,
        linktestEnabled: false,
      });
      await store.createSession({
        name: "Host",
        role: "host",
        mode: "active",
        port: DEFAULT_HSMS_PORT,
        sessionId: 10,
        linktestEnabled: false,
      });
      try {
        await store.persistState();
      } catch {
        /* first-run persist optional / 首次持久化可失败 */
      }
    } else if (!store.activeSessionId && store.sessions[0]) {
      await store.selectSession(store.sessions[0].id);
    }
  } catch (e) {
    ElMessage.error(t("msg.initFailed", { error: String(e) }));
  }
});

const sessionMenu = ref({
  visible: false,
  x: 0,
  y: 0,
  session: null as { id: string; name: string; open: boolean } | null,
});

function hideSessionMenu() {
  sessionMenu.value.visible = false;
}

function showSessionMenu(e: MouseEvent, s: { id: string; name: string; open: boolean }) {
  e.preventDefault();
  sessionMenu.value = { visible: true, x: e.clientX, y: e.clientY, session: s };
}

const hasClosedSessions = computed(() => store.sessions.some((s) => !s.open));
const hasOpenSessions = computed(() => store.sessions.some((s) => s.open));

async function onOpenAll() {
  try {
    await store.openAllSessions();
    ElMessage.success(t("app.allOpened"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onCloseAll() {
  try {
    await store.closeAllSessions();
    ElMessage.success(t("app.allClosed"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onDuplicateSession(id: string) {
  try {
    const dup = await store.duplicateSession(id, t("app.copySuffix"));
    await store.persistState();
    ElMessage.success(t("app.sessionDuplicated", { name: dup.name }));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onSessionMenuAction(action: "toggle" | "duplicate" | "delete") {
  const s = sessionMenu.value.session;
  hideSessionMenu();
  if (!s) return;
  if (action === "duplicate") {
    await onDuplicateSession(s.id);
  } else if (action === "delete") {
    await onRemove(s.id);
  } else if (action === "toggle") {
    try {
      if (s.open) await store.closeSession(s.id);
      else await store.openSession(s.id);
    } catch (e) {
      showError(e, s.id);
    }
  }
}

onMounted(() => document.addEventListener("click", hideSessionMenu));
onUnmounted(() => {
  document.removeEventListener("click", hideSessionMenu);
  unlistenError?.();
});

async function onAdd() {
  try {
    await store.createSession();
    await store.persistState();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onAddLoopback() {
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const list = await invoke<{ id: string }[]>("session_create_loopback_pair", {
      port: DEFAULT_HSMS_PORT,
    });
    await store.refreshList();
    if (list[0]) await store.selectSession(list[0].id);
    await store.persistState();
    ElMessage.success(t("msg.pairCreated"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onRemove(id: string) {
  try {
    await ElMessageBox.confirm(t("msg.removeSession"), t("msg.confirm"), {
      type: "warning",
    });
    await store.removeSession(id);
    await store.persistState();
  } catch {
    /* cancelled / 用户取消 */
  }
}

async function onSaveConfig(config: SessionConfig) {
  if (!store.activeSessionId) return;
  try {
    await store.saveConfig(store.activeSessionId, config);
    await store.persistState();
    ElMessage.success(t("msg.configApplied"));
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onOpen(config: SessionConfig) {
  if (!store.activeSessionId) return;
  try {
    await store.saveConfig(store.activeSessionId, config);
    try {
      await store.persistState();
    } catch {
      /* persist optional / 持久化失败不挡打开 */
    }
    await store.openSession(store.activeSessionId);
  } catch (e) {
    showError(e, store.activeSessionId ?? undefined);
  }
}

async function onClose() {
  if (!store.activeSessionId) return;
  try {
    await store.closeSession(store.activeSessionId);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onClearLogs() {
  if (!store.activeSessionId) return;
  try {
    await store.clearLogs(store.activeSessionId);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function onRefreshLogs() {
  if (!store.activeSessionId) return;
  try {
    await store.loadLogs(store.activeSessionId);
  } catch {
    /* live events usually enough / 实时事件通常已覆盖 */
  }
}

async function onPersist() {
  try {
    await store.persistState();
  } catch (e) {
    // a silent failure here would lose the edits on quit
    ElMessage.error({ message: t("msg.saveFailed", { error: String(e) }), grouping: true });
  }
}

const scenarioPicker = ref<InstanceType<typeof UiFilePicker> | null>(null);

function onScenario(command: string) {
  if (command === "export") void exportScenario();
  else scenarioPicker.value?.open();
}

async function exportScenario() {
  try {
    const path = await store.saveScenario();
    await ElMessageBox.confirm(t("scenario.saved", { path }), t("scenario.title"), {
      confirmButtonText: t("scenario.reveal"),
      cancelButtonText: t("scenario.done"),
    });
    await revealItemInDir(path);
  } catch (e) {
    if (e !== "cancel" && e !== "close") ElMessage.error(String(e));
  }
}

async function onScenarioFile(file: File) {
  if (store.sessions.some((s) => s.open)) {
    ElMessage.warning(t("scenario.closeFirst"));
    return;
  }
  try {
    await ElMessageBox.confirm(t("scenario.replace", { name: file.name }), t("scenario.title"), {
      type: "warning",
    });
  } catch {
    return; // cancelled / 用户取消
  }
  try {
    // keep a copy of what is about to be replaced
    const backup = await store.saveScenario();
    await store.importScenarioJson(await file.text());
    await store.persistState();
    ElMessage.success({ message: t("scenario.imported", { path: backup }), duration: 8000, showClose: true });
  } catch (e) {
    ElMessage.error(t("scenario.importFailed", { error: String(e) }));
  }
}

/** Tell the user if the saved state was damaged or unreadable at startup. */
async function showLoadNotice() {
  const notice = await invoke<{ kind: string; path: string; error: string } | null>("app_load_notice");
  if (!notice) return;
  await ElMessageBox.alert(
    `${t(`msg.state.${notice.kind}`, { path: notice.path })}\n\n${notice.error}`,
    t("msg.stateTitle"),
    { type: "warning" },
  ).catch(() => {});
}
</script>

<template>
  <el-config-provider :locale="epLocale">
    <div class="app-shell">
      <header class="app-header">
        <div class="brand">
          <img class="brand-logo" src="/logo.svg" alt="" />
          <span class="brand-title">{{ t("app.title") }}</span>
          <span class="ui-muted">{{ t("app.subtitle") }}</span>
        </div>
        <div class="header-meta">
          <el-select
            v-model="themeModel"
            size="small"
            class="theme-select"
            :title="t('app.theme')"
            @change="onThemeChange"
          >
            <el-option :label="t('app.themeLight')" value="light" />
            <el-option :label="t('app.themeDark')" value="dark" />
          </el-select>
          <el-select
            v-model="localeModel"
            size="small"
            class="lang-select"
            :title="t('app.lang')"
          >
            <el-option :label="t('app.zh')" value="zh-CN" />
            <el-option :label="t('app.en')" value="en-US" />
          </el-select>
          <el-dropdown trigger="click" @command="onScenario">
            <el-button size="small">{{ t("scenario.title") }}</el-button>
            <template #dropdown>
              <el-dropdown-menu>
                <el-dropdown-item command="export">{{ t("scenario.export") }}</el-dropdown-item>
                <el-dropdown-item command="import">{{ t("scenario.import") }}</el-dropdown-item>
              </el-dropdown-menu>
            </template>
          </el-dropdown>
          <UiFilePicker ref="scenarioPicker" accept=".json" @pick="onScenarioFile" />
          <el-button
            size="small"
            :loading="updateBusy"
            @click="runUpdateCheck(false)"
          >
            {{ t("app.checkUpdate") }}
          </el-button>
          <el-button size="small" @click="showAbout">
            {{ t("app.about") }}
          </el-button>
          <el-tag v-if="appVersion" size="small" effect="plain">v{{ appVersion }}</el-tag>
        </div>
      </header>

      <div class="app-body">
        <aside class="sidebar">
          <UiPanelHeader bar :title="t('app.sessions')">
              <el-button
                size="small"
                :title="t('app.pairTitle')"
                @click="onAddLoopback"
              >
                {{ t("app.pair") }}
              </el-button>
              <el-button size="small" type="primary" :loading="store.busy" @click="onAdd">
                +
              </el-button>
          </UiPanelHeader>
          <div v-if="store.sessions.length > 0" class="sidebar-batch">
            <el-button
              size="small"
              class="batch-btn"
              :disabled="!hasClosedSessions || store.busy"
              @click="onOpenAll"
            >
              {{ t("app.openAll") }}
            </el-button>
            <el-button
              size="small"
              class="batch-btn"
              :disabled="!hasOpenSessions || store.busy"
              @click="onCloseAll"
            >
              {{ t("app.closeAll") }}
            </el-button>
          </div>
          <div class="session-list">
            <div
              v-for="s in store.sessions"
              :key="s.id"
              class="session-item"
              :class="{ active: s.id === store.activeSessionId }"
              @contextmenu="showSessionMenu($event, s)"
            >
              <button
                type="button"
                class="pick"
                :aria-current="s.id === store.activeSessionId || undefined"
                @click="store.selectSession(s.id)"
              >
                <span
                  class="ui-dot"
                  :class="{
                    'is-ok': s.open && s.hsmsState === 'Selected',
                    'is-wait': s.open && s.hsmsState !== 'Selected',
                  }"
                />
                <span class="name ui-ellipsis" :title="s.name">{{ s.name }}</span>
                <span class="ui-muted">{{ s.hsmsState }}</span>
              </button>
              <button
                type="button"
                class="rm"
                :title="t('app.removeNamed', { name: s.name })"
                :aria-label="t('app.removeNamed', { name: s.name })"
                @click="onRemove(s.id)"
              >
                ×
              </button>
            </div>
            <div v-if="store.sessions.length === 0" class="ui-empty">
              {{ t("app.noSessions") }}
            </div>
          </div>
        </aside>

        <main class="main-panel">
          <SessionView
            v-if="store.activeSession && store.activeConfig"
            :key="store.activeSession.id"
            :summary="store.activeSession"
            :config="store.activeConfig"
            :logs="store.activeLogs"
            :busy="store.busy"
            @save="onSaveConfig"
            @open="onOpen"
            @close="onClose"
            @clear-logs="onClearLogs"
            @refresh-logs="onRefreshLogs"
            @persist="onPersist"
          />
          <div v-else class="empty-main">{{ t("app.emptyMain") }}</div>
        </main>
      </div>

      <teleport to="body">
        <ul
          v-if="sessionMenu.visible && sessionMenu.session"
          class="ui-menu"
          :style="{ left: sessionMenu.x + 'px', top: sessionMenu.y + 'px' }"
          @click.stop
        >
          <li @click="onSessionMenuAction('toggle')">
            {{ sessionMenu.session.open ? t("app.closeSession") : t("app.openSession") }}
          </li>
          <li @click="onSessionMenuAction('duplicate')">
            {{ t("app.duplicateSession") }}
          </li>
          <li class="sep" />
          <li
            :class="{ disabled: sessionMenu.session.open }"
            @click="!sessionMenu.session.open && onSessionMenuAction('delete')"
          >
            {{ t("app.deleteSession") }}
          </li>
        </ul>
      </teleport>
    </div>
  </el-config-provider>
</template>

<style scoped>
.app-shell {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--bg);
  color: var(--text);
}

.app-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 48px;
  padding: 0 var(--space-4);
  border-bottom: 1px solid var(--border);
  background: var(--header-bg);
  flex-shrink: 0;
}

.brand {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.brand-logo {
  width: 28px;
  height: 28px;
}

.brand-title {
  font-weight: 600;
  font-size: var(--text-md);
}

.header-meta {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.lang-select {
  width: 110px;
}

.theme-select {
  width: 100px;
}

.app-body {
  display: flex;
  flex: 1;
  min-height: 0;
}

.sidebar {
  width: 200px;
  border-right: 1px solid var(--border);
  background: var(--panel);
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
}

.sidebar-batch {
  display: flex;
  gap: var(--space-1);
  padding: var(--space-1) var(--space-2);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.batch-btn {
  flex: 1;
}

.session-list {
  flex: 1;
  overflow: auto;
  padding: 0;
}

.session-item {
  display: flex;
  align-items: stretch;
  border-bottom: 1px solid var(--border);
}

.pick {
  flex: 1;
  min-width: 0;
  display: grid;
  grid-template-columns: 10px 1fr auto;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-3) var(--space-2) var(--space-3) var(--space-3);
  border: none;
  background: transparent;
  color: inherit;
  cursor: pointer;
  text-align: left;
  font: inherit;
}

.session-item:hover {
  background: var(--surface-hover);
}

.session-item.active {
  background: var(--surface-active);
  box-shadow: inset 3px 0 0 var(--el-color-primary);
}

.name {
  font-size: var(--text-sm);
}

.rm {
  border: none;
  background: transparent;
  color: var(--danger);
  cursor: pointer;
  font-size: var(--text-md);
  line-height: 1;
  padding: 0 var(--space-3) 0 var(--space-1);
}

.main-panel {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.empty-main {
  margin: auto;
  color: var(--muted);
}
</style>
