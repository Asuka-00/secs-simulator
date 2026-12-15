//! Multi-session manager.

pub mod config;
pub mod log;
pub mod runtime;
pub mod templates;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use uuid::Uuid;

use crate::catalog::{MessageCatalog, PrefabMessage};
use crate::error::{AppError, AppResult};
use crate::flow::{Flow, FlowRuntime};
use crate::persistence::{
    AppPersistState, AppSettings, ScenarioFile, SessionSnapshot,
};
use config::{ConnectionMode, Role, SessionConfig};
use log::{LogDirection, LogEntry, SessionLog};
use runtime::{
    emit_session_event, new_shared_vars, push_log, synthetic_secs1_tx_log, SessionEvent,
    SessionRuntime, WireMessage,
};

/// Frontend-facing session summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub name: String,
    pub open: bool,
    pub hsms_state: String,
}

/// In-memory session handle.
pub struct Session {
    pub id: String,
    pub config: SessionConfig,
    pub open: bool,
    pub hsms_state: String,
    pub logs: SessionLog,
    pub catalog: MessageCatalog,
    pub flows: Vec<Flow>,
    pub vars: HashMap<String, String>,
    runtime: Option<SessionRuntime>,
    flow_rt: Option<FlowRuntime>,
}

impl Session {
    fn summary(&self) -> SessionSummary {
        SessionSummary {
            id: self.id.clone(),
            name: self.config.name.clone(),
            open: self.open,
            hsms_state: self.hsms_state.clone(),
        }
    }
}

/// Process-wide multi-session manager.
#[derive(Default)]
pub struct SessionManager {
    sessions: HashMap<String, Session>,
    settings: AppSettings,
    /// Set at startup when the state file could not be used as it was.
    pub load_notice: Option<crate::persistence::LoadNotice>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self {
            sessions: HashMap::new(),
            settings: AppSettings::default(),
            load_notice: None,
        }
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: AppSettings) {
        self.settings = settings;
    }

    /// Snapshot closed+open configs (runtime not included).
    pub fn snapshot(&self) -> AppPersistState {
        let mut sessions: Vec<SessionSnapshot> = self
            .sessions
            .values()
            .map(|s| SessionSnapshot {
                id: s.id.clone(),
                config: s.config.clone(),
                catalog: s.catalog.clone(),
                flows: s.flows.clone(),
                vars: s.vars.clone(),
            })
            .collect();
        sessions.sort_by(|a, b| a.config.name.cmp(&b.config.name).then(a.id.cmp(&b.id)));
        AppPersistState {
            version: 1,
            settings: self.settings.clone(),
            sessions,
        }
    }

    pub fn to_scenario(&self, name: impl Into<String>) -> ScenarioFile {
        let snap = self.snapshot();
        ScenarioFile {
            version: 1,
            name: name.into(),
            sessions: snap.sessions,
        }
    }

    /// Replace all sessions from snapshot (must have no open sessions).
    pub fn restore_snapshot(&mut self, state: AppPersistState) -> AppResult<()> {
        if self.sessions.values().any(|s| s.open) {
            return Err(AppError::Message(
                "close all sessions before restore/import".into(),
            ));
        }
        self.settings = state.settings;
        self.sessions.clear();
        for snap in state.sessions {
            let session = Session {
                id: snap.id.clone(),
                config: snap.config,
                open: false,
                hsms_state: "NotConnected".into(),
                logs: SessionLog::new(self.settings.log_capacity.max(1)),
                catalog: snap.catalog,
                flows: snap.flows,
                vars: snap.vars,
                runtime: None,
                flow_rt: None,
            };
            self.sessions.insert(snap.id, session);
        }
        Ok(())
    }

    pub fn import_scenario(&mut self, scenario: ScenarioFile) -> AppResult<usize> {
        let n = scenario.sessions.len();
        // any JSON object parses; importing nothing would wipe every session
        if n == 0 {
            return Err(AppError::Message("the file has no sessions".into()));
        }
        self.restore_snapshot(AppPersistState {
            version: scenario.version,
            settings: self.settings.clone(),
            sessions: scenario.sessions,
        })?;
        Ok(n)
    }

    pub fn list(&self) -> Vec<SessionSummary> {
        let mut out: Vec<_> = self.sessions.values().map(Session::summary).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        out
    }

    pub fn session_ref(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    pub fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.get_mut(id)
    }

    pub fn create(&mut self, config: Option<SessionConfig>) -> SessionSummary {
        let mut config = config.unwrap_or_default();
        if config.name.trim().is_empty() {
            config.name = format!("Session {}", self.sessions.len() + 1);
        }
        let id = Uuid::new_v4().to_string();
        let capacity = self.settings.log_capacity.max(1);
        let session = Session {
            id: id.clone(),
            config,
            open: false,
            hsms_state: "NotConnected".into(),
            logs: SessionLog::new(capacity),
            catalog: crate::catalog::default_catalog(),
            flows: Vec::new(),
            vars: HashMap::new(),
            runtime: None,
            flow_rt: None,
        };
        let summary = session.summary();
        self.sessions.insert(id, session);
        summary
    }

    pub fn remove(&mut self, id: &str) -> AppResult<()> {
        let Some(session) = self.sessions.get(id) else {
            return Err(AppError::Message(format!("session not found: {id}")));
        };
        if session.open {
            return Err(AppError::Message(
                "session is open; close it before remove".into(),
            ));
        }
        self.sessions.remove(id);
        Ok(())
    }

    /// Clone a session (config, catalog, flows, vars) with a fresh ID.
    pub fn duplicate(&mut self, id: &str, suffix: &str) -> AppResult<SessionSummary> {
        let src = self
            .sessions
            .get(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        let mut config = src.config.clone();
        config.name = format!("{}{}", config.name, suffix);
        let catalog = src.catalog.clone();
        let flows = src.flows.clone();
        let vars = src.vars.clone();
        let new_id = Uuid::new_v4().to_string();
        let capacity = self.settings.log_capacity.max(1);
        let session = Session {
            id: new_id.clone(),
            config,
            open: false,
            hsms_state: "NotConnected".into(),
            logs: SessionLog::new(capacity),
            catalog,
            flows,
            vars,
            runtime: None,
            flow_rt: None,
        };
        let summary = session.summary();
        self.sessions.insert(new_id, session);
        Ok(summary)
    }

    pub fn get_vars(&self, id: &str) -> AppResult<HashMap<String, String>> {
        self.sessions
            .get(id)
            .map(|s| s.vars.clone())
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn set_vars(
        &mut self,
        id: &str,
        vars: HashMap<String, String>,
    ) -> AppResult<HashMap<String, String>> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.vars = vars.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut g) = rt.vars.lock() {
                *g = vars.clone();
            }
        }
        Ok(vars)
    }

    pub fn set_ar_delay(&mut self, id: &str, delay_ms: u64) -> AppResult<()> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.config.ar_delay_ms = delay_ms;
        if let Some(rt) = session.runtime.as_ref() {
            rt.set_ar_delay(delay_ms);
        }
        Ok(())
    }

    pub fn update_config(&mut self, id: &str, config: SessionConfig) -> AppResult<SessionSummary> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        if session.open {
            return Err(AppError::Message(
                "cannot update full config while session is open".into(),
            ));
        }
        session.config = config;
        Ok(session.summary())
    }

    pub fn get_config(&self, id: &str) -> AppResult<SessionConfig> {
        self.sessions
            .get(id)
            .map(|s| s.config.clone())
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn get_summary(&self, id: &str) -> AppResult<SessionSummary> {
        self.sessions
            .get(id)
            .map(Session::summary)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn get_catalog(&self, id: &str) -> AppResult<MessageCatalog> {
        self.sessions
            .get(id)
            .map(|s| s.catalog.clone())
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn set_catalog(&mut self, id: &str, catalog: MessageCatalog) -> AppResult<()> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.catalog = catalog.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut c) = rt.catalog.lock() {
                *c = Arc::new(catalog);
            }
        }
        Ok(())
    }

    pub fn upsert_message(&mut self, id: &str, mut msg: PrefabMessage) -> AppResult<MessageCatalog> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        msg.sync_body_sml_from_tree();
        session.catalog.upsert(msg);
        let cat = session.catalog.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut c) = rt.catalog.lock() {
                *c = Arc::new(cat.clone());
            }
        }
        Ok(cat)
    }

    pub fn remove_message(&mut self, id: &str, message_id: &str) -> AppResult<MessageCatalog> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.catalog.remove(message_id);
        let cat = session.catalog.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut c) = rt.catalog.lock() {
                *c = Arc::new(cat.clone());
            }
        }
        Ok(cat)
    }

    pub fn import_smd(
        &mut self,
        id: &str,
        xml: &str,
        source: &str,
    ) -> AppResult<(usize, MessageCatalog)> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        let n = session.catalog.import_smd(xml, source)?;
        let cat = session.catalog.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut c) = rt.catalog.lock() {
                *c = Arc::new(cat.clone());
            }
        }
        Ok((n, cat))
    }

    pub fn export_smd(&self, id: &str) -> AppResult<String> {
        let session = self
            .sessions
            .get(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        Ok(session.catalog.export_smd())
    }

    pub fn add_message_from_sml(
        &mut self,
        id: &str,
        sml: &str,
        log_dir: Option<&str>,
        name: Option<String>,
    ) -> AppResult<(PrefabMessage, MessageCatalog)> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        let is_tx = matches!(log_dir, Some("tx" | "TX"));
        let direction = match (&session.config.role, is_tx) {
            (Role::Host, true) | (Role::Equipment, false) => "H->E".to_string(),
            (Role::Host, false) | (Role::Equipment, true) => "H<-E".to_string(),
        };
        let msg = PrefabMessage::from_sml(sml, direction, name)?;
        session.catalog.upsert(msg.clone());
        let cat = session.catalog.clone();
        if let Some(rt) = session.runtime.as_ref() {
            if let Ok(mut c) = rt.catalog.lock() {
                *c = Arc::new(cat.clone());
            }
        }
        Ok((msg, cat))
    }

    pub fn get_logs(&self, id: &str) -> AppResult<Vec<LogEntry>> {
        self.sessions
            .get(id)
            .map(|s| s.logs.entries())
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn get_flows(&self, id: &str) -> AppResult<Vec<Flow>> {
        self.sessions
            .get(id)
            .map(|s| s.flows.clone())
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))
    }

    pub fn set_flows(&mut self, id: &str, flows: Vec<Flow>) -> AppResult<()> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.flows = flows.clone();
        if let Some(rt) = session.flow_rt.as_ref() {
            rt.set_flows(flows);
        }
        Ok(())
    }

    pub fn flow_run(
        manager: &SharedSessionManager,
        id: &str,
        flow_id: &str,
    ) -> AppResult<()> {
        let rt = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .session_ref(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if !session.open {
                return Err(AppError::Message("session is not open".into()));
            }
            session
                .flow_rt
                .clone()
                .ok_or_else(|| AppError::Message("session is not open".into()))?
        };
        rt.start_manual(flow_id)
    }

    pub fn flow_stop(
        manager: &SharedSessionManager,
        id: &str,
        flow_id: &str,
    ) -> AppResult<()> {
        let guard = manager
            .lock()
            .map_err(|e| AppError::Message(e.to_string()))?;
        let session = guard
            .session_ref(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        if let Some(rt) = session.flow_rt.as_ref() {
            rt.stop_flow(flow_id);
        }
        Ok(())
    }

    pub fn flow_running(manager: &SharedSessionManager, id: &str, flow_id: &str) -> bool {
        manager
            .lock()
            .ok()
            .and_then(|g| g.session_ref(id).and_then(|s| s.flow_rt.clone()))
            .map(|rt| rt.is_running(flow_id))
            .unwrap_or(false)
    }

    pub fn running_flow_ids(manager: &SharedSessionManager, id: &str) -> Vec<String> {
        manager
            .lock()
            .ok()
            .and_then(|g| g.session_ref(id).and_then(|s| s.flow_rt.clone()))
            .map(|rt| rt.running_ids())
            .unwrap_or_default()
    }

    pub fn clear_logs(&mut self, id: &str) -> AppResult<()> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
        session.logs.clear();
        Ok(())
    }

    /// Open HSMS/SECS-I for session (background select/retry). Emits `session-event` when `app` set.
    pub fn open_session(
        manager: &SharedSessionManager,
        id: &str,
        app: Option<AppHandle>,
    ) -> AppResult<SessionSummary> {
        let (config, catalog, flows, vars_init) = {
            let mut guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get_mut(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if session.open {
                return Err(AppError::Message("session already open".into()));
            }
            (
                session.config.clone(),
                session.catalog.clone(),
                session.flows.clone(),
                session.vars.clone(),
            )
        };

        let shared_vars = new_shared_vars(vars_init);
        let flow_rt = FlowRuntime::new(
            id,
            flows,
            Arc::clone(&shared_vars),
            Arc::clone(manager),
            app.clone(),
        );
        let runtime = match SessionRuntime::start(
            id.to_string(),
            &config,
            catalog,
            shared_vars,
            Arc::clone(manager),
            app.clone(),
            Some(flow_rt.clone()),
        ) {
            Ok(rt) => rt,
            Err(e) => {
                flow_rt.shutdown();
                emit_session_event(&app, SessionEvent::error(id, e.to_string()));
                return Err(e);
            }
        };

        let summary = {
            let mut guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get_mut(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            session.open = true;
            session.hsms_state = runtime.hsms_state();
            session.runtime = Some(runtime);
            if session.hsms_state == "Selected" {
                flow_rt.on_hsms("Selected");
            }
            session.flow_rt = Some(flow_rt);
            session.summary()
        };

        emit_session_event(
            &app,
            SessionEvent::state(id, true, &summary.hsms_state),
        );
        Ok(summary)
    }

    /// Close HSMS for session.
    pub fn close_session(
        manager: &SharedSessionManager,
        id: &str,
        app: Option<AppHandle>,
    ) -> AppResult<SessionSummary> {
        let (runtime, flow_rt) = {
            let mut guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get_mut(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if !session.open {
                return Err(AppError::Message("session is not open".into()));
            }
            session.open = false;
            (session.runtime.take(), session.flow_rt.take())
        };

        if let Some(rt) = flow_rt {
            rt.shutdown();
        }
        if let Some(rt) = runtime {
            rt.close();
        }

        push_log(
            manager,
            &app,
            id,
            LogEntry::system("closed"),
        );

        let summary = {
            let mut guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get_mut(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            session.open = false;
            session.hsms_state = "NotConnected".into();
            session.summary()
        };

        emit_session_event(&app, SessionEvent::state(id, false, "NotConnected"));
        Ok(summary)
    }

    /// Open every closed session (Passive sessions first so loopback pairs connect smoothly).
    pub fn open_all(
        manager: &SharedSessionManager,
        app: Option<AppHandle>,
    ) -> AppResult<Vec<SessionSummary>> {
        let ids: Vec<(String, bool)> = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let mut items: Vec<(String, bool, String)> = guard
                .sessions
                .values()
                .filter(|s| !s.open)
                .map(|s| {
                    (
                        s.id.clone(),
                        matches!(s.config.mode, ConnectionMode::Passive),
                        s.config.name.clone(),
                    )
                })
                .collect();
            // Passive first, then deterministic by name
            items.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
            items.into_iter().map(|(id, p, _)| (id, p)).collect()
        };
        let mut errors = Vec::new();
        let mut opened_passive = false;
        for (id, is_passive) in ids {
            if !is_passive && opened_passive {
                thread::sleep(Duration::from_millis(80));
                opened_passive = false;
            }
            match Self::open_session(manager, &id, app.clone()) {
                Ok(_) => {
                    if is_passive {
                        opened_passive = true;
                    }
                }
                Err(e) => errors.push(e.to_string()),
            }
        }
        let guard = manager
            .lock()
            .map_err(|e| AppError::Message(e.to_string()))?;
        if !errors.is_empty() {
            return Err(AppError::Message(errors.join("; ")));
        }
        Ok(guard.list())
    }

    /// Close every open session.
    pub fn close_all(
        manager: &SharedSessionManager,
        app: Option<AppHandle>,
    ) -> AppResult<Vec<SessionSummary>> {
        let ids: Vec<String> = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            guard
                .sessions
                .values()
                .filter(|s| s.open)
                .map(|s| s.id.clone())
                .collect()
        };
        for id in ids {
            let _ = Self::close_session(manager, &id, app.clone());
        }
        let guard = manager
            .lock()
            .map_err(|e| AppError::Message(e.to_string()))?;
        Ok(guard.list())
    }

    /// Send a manual HSMS Linktest.req and wait for Linktest.rsp.
    pub fn send_linktest(
        manager: &SharedSessionManager,
        id: &str,
        app: Option<AppHandle>,
    ) -> AppResult<bool> {
        let transport_rt = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if !session.open {
                return Err(AppError::Message("session is not open".into()));
            }
            let rt = session
                .runtime
                .as_ref()
                .ok_or_else(|| AppError::Message("session is not open".into()))?;
            rt.transport.clone()
        };
        let ok = match transport_rt {
            runtime::LiveTransport::Hsms(c) => c
                .send_linktest()
                .map_err(|e| AppError::Message(format!("linktest failed: {e}")))?,
            _ => {
                return Err(AppError::Message(
                    "Linktest is only supported for HSMS-SS".into(),
                ));
            }
        };
        push_log(
            manager,
            &app,
            id,
            LogEntry::system(if ok {
                "manual Linktest.req → Linktest.rsp OK"
            } else {
                "manual Linktest.req failed"
            }),
        );
        Ok(ok)
    }

    /// Send a manual HSMS Separate.req to test peer reconnect behavior.
    pub fn send_separate(
        manager: &SharedSessionManager,
        id: &str,
        app: Option<AppHandle>,
    ) -> AppResult<()> {
        let transport_rt = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if !session.open {
                return Err(AppError::Message("session is not open".into()));
            }
            let rt = session
                .runtime
                .as_ref()
                .ok_or_else(|| AppError::Message("session is not open".into()))?;
            rt.transport.clone()
        };
        match transport_rt {
            runtime::LiveTransport::Hsms(c) => c
                .separate()
                .map_err(|e| AppError::Message(format!("separate failed: {e}")))?,
            _ => {
                return Err(AppError::Message(
                    "Separate is only supported for HSMS-SS".into(),
                ));
            }
        }
        push_log(manager, &app, id, LogEntry::system("sent manual Separate.req"));
        Ok(())
    }

    /// Send a Stream 9 error message (S9F1/3/5/7/9/11) with MHEAD (last inbound header or zeros).
    pub fn send_s9(
        manager: &SharedSessionManager,
        id: &str,
        function: i32,
        header_hex: Option<&str>,
        app: Option<AppHandle>,
    ) -> AppResult<()> {
        if !matches!(function, 1 | 3 | 5 | 7 | 9 | 11) {
            return Err(AppError::Message(format!(
                "unsupported S9 function: S9F{function}"
            )));
        }
        let header10 = if let Some(raw) = header_hex.map(str::trim).filter(|s| !s.is_empty()) {
            let bytes: Result<Vec<u8>, _> = raw
                .split_whitespace()
                .map(|p| u8::from_str_radix(p.trim_start_matches("0x").trim_start_matches("0X"), 16))
                .collect();
            let bytes = bytes.map_err(|_| AppError::Message("invalid header hex".into()))?;
            if bytes.len() != 10 {
                return Err(AppError::Message(format!(
                    "S9 MHEAD must be 10 bytes, got {}",
                    bytes.len()
                )));
            }
            bytes
        } else {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            let rt = session
                .runtime
                .as_ref()
                .ok_or_else(|| AppError::Message("session is not open".into()))?;
            rt.last_header10().to_vec()
        };
        let body = secs4rs::secs2::Secs2::binary(header10)
            .map_err(|e| AppError::Message(format!("S9 body: {e}")))?;
        Self::send_data(manager, id, 9, function, false, body)?;
        push_log(
            manager,
            &app,
            id,
            LogEntry::system(format!("sent fault S9F{function}")),
        );
        Ok(())
    }

    /// Send DATA via live runtime.
    ///
    /// Even-function sends reuse the newest unanswered inbound W-bit primary
    /// (`send_data_reply`) so a manual S6F12 completes the peer's T3 wait.
    ///
    /// Does **not** hold the manager lock across wire I/O (pass-through loggers re-enter the lock).
    pub fn send_data(
        manager: &SharedSessionManager,
        id: &str,
        stream: i32,
        function: i32,
        wbit: bool,
        body: secs4rs::secs2::Secs2,
    ) -> AppResult<Option<WireMessage>> {
        Self::send_data_to(manager, id, stream, function, wbit, body, None)
    }

    /// [`send_data`] where a secondary answers the primary `to`, not just the newest one.
    pub fn send_data_to(
        manager: &SharedSessionManager,
        id: &str,
        stream: i32,
        function: i32,
        wbit: bool,
        body: secs4rs::secs2::Secs2,
        to: Option<&WireMessage>,
    ) -> AppResult<Option<WireMessage>> {
        let (transport, reply_to, is_secs1, suppress_tx, app_h) = {
            let guard = manager
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            let session = guard
                .sessions
                .get(id)
                .ok_or_else(|| AppError::Message(format!("session not found: {id}")))?;
            if !session.open {
                return Err(AppError::Message("session is not open".into()));
            }
            let rt = session
                .runtime
                .as_ref()
                .ok_or_else(|| AppError::Message("session is not open".into()))?;
            let reply_to = if function % 2 == 0 {
                rt.take_pending_reply(stream, function, to)
            } else {
                None
            };
            let suppress_tx = session
                .catalog
                .should_suppress_log(&session.config.role, stream, function, true);
            (
                rt.transport.clone(),
                reply_to,
                rt.transport.is_secs1(),
                suppress_tx,
                rt.app.clone(),
            )
        };
        if let Some(primary) = reply_to {
            let body_for_log = is_secs1.then(|| body.clone());
            transport.send_data_reply(&primary, stream, function, wbit, body)?;
            if let Some(b) = body_for_log {
                if !suppress_tx {
                    push_log(
                        manager,
                        &app_h,
                        id,
                        synthetic_secs1_tx_log(
                            stream,
                            function,
                            wbit,
                            primary.system_bytes_key() as u32,
                            &b,
                        ),
                    );
                }
            }
            return Ok(None);
        }
        let body_for_log = is_secs1.then(|| body.clone());
        let reply = transport.send_data(stream, function, wbit, body)?;
        if let Some(b) = body_for_log {
            let sys = reply
                .as_ref()
                .map(|r| r.system_bytes_key() as u32)
                .unwrap_or(0);
            if !suppress_tx {
                push_log(
                    manager,
                    &app_h,
                    id,
                    synthetic_secs1_tx_log(stream, function, wbit, sys, &b),
                );
            }
            if let Some(ref r) = reply {
                let suppress_rx = manager
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.session_ref(id).map(|s| {
                            s.catalog.should_suppress_log(
                                &s.config.role,
                                r.get_stream(),
                                r.get_function(),
                                false,
                            )
                        })
                    })
                    .unwrap_or(false);
                if !suppress_rx {
                    push_log(manager, &app_h, id, r.to_log_entry(LogDirection::Rx));
                }
            }
        }
        Ok(reply)
    }

    /// Like [`send_data`], but a W-bit primary returns immediately and waits T3
    /// on a background thread so the UI command pool stays free for a manual reply.
    pub fn send_data_ui(
        manager: &SharedSessionManager,
        id: &str,
        stream: i32,
        function: i32,
        wbit: bool,
        body: secs4rs::secs2::Secs2,
        app: Option<tauri::AppHandle>,
    ) -> AppResult<Option<WireMessage>> {
        let wait_async = wbit && function % 2 == 1 && app.is_some();
        if !wait_async {
            return Self::send_data(manager, id, stream, function, wbit, body);
        }
        let mgr = Arc::clone(manager);
        let sid = id.to_string();
        thread::spawn(move || {
            match Self::send_data(&mgr, &sid, stream, function, true, body) {
                Ok(Some(reply)) => {
                    let info = crate::sml_bridge::reply_info(&reply);
                    emit_session_event(
                        &app,
                        SessionEvent::send_done(
                            &sid,
                            format!("S{stream}F{function} W → {}", info.summary),
                        ),
                    );
                }
                Ok(None) => {}
                Err(e) => {
                    push_log(&mgr, &app, &sid, LogEntry::system(e.to_string()));
                    emit_session_event(&app, SessionEvent::error(&sid, e.to_string()));
                }
            }
        });
        Ok(None)
    }

    /// Parse SML and send as HSMS DATA primary. If W-bit, waits for reply (T3).
    pub fn send_sml(
        manager: &SharedSessionManager,
        id: &str,
        sml: &str,
    ) -> AppResult<crate::sml_bridge::SendSmlResult> {
        use crate::sml_bridge::{reply_info, parse_sml, SendSmlResult};

        let msg = parse_sml(sml)?;
        let stream = msg.get_stream();
        let function = msg.get_function();
        let wbit = msg.wbit();
        let body = msg.secs2().clone();
        let w = if wbit { " W" } else { "" };
        let summary = format!("S{stream}F{function}{w}");

        let reply_msg = Self::send_data(manager, id, stream, function, wbit, body)?;
        let reply = reply_msg.as_ref().map(reply_info);

        Ok(SendSmlResult {
            stream,
            function,
            wbit,
            summary,
            reply,
            waiting: false,
        })
    }
}

/// Shared app state for Tauri.
pub type SharedSessionManager = Arc<Mutex<SessionManager>>;

pub fn new_shared() -> SharedSessionManager {
    Arc::new(Mutex::new(SessionManager::new()))
}

/// Wait until session reaches Selected.
pub fn wait_until_selected(manager: &SharedSessionManager, id: &str, timeout: Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if let Ok(g) = manager.lock() {
            if let Some(s) = g.session_ref(id) {
                if s.hsms_state == "Selected" {
                    return true;
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::config::{ConnectionMode, Role};
    use crate::session::log::LogDirection;
    use secs4rs::secs2::Secs2;

    fn seed_pair(manager: &SharedSessionManager, port: u16) -> (String, String) {
        let equip = {
            let mut g = manager.lock().unwrap();
            g.create(Some(SessionConfig {
                name: "Equip".into(),
                role: Role::Equipment,
                mode: ConnectionMode::Passive,
                ip: "127.0.0.1".into(),
                port,
                session_id: 10,
                linktest_enabled: false,
                rebind_if_passive: true,
                t3: 5.0,
                t5: 1.0,
                t6: 5.0,
                t7: 10.0,
                t8: 5.0,
                ..SessionConfig::default()
            }))
        };
        let host = {
            let mut g = manager.lock().unwrap();
            g.create(Some(SessionConfig {
                name: "Host".into(),
                role: Role::Host,
                mode: ConnectionMode::Active,
                ip: "127.0.0.1".into(),
                port,
                session_id: 10,
                linktest_enabled: false,
                rebind_if_passive: false,
                t3: 5.0,
                t5: 1.0,
                t6: 5.0,
                t7: 10.0,
                t8: 5.0,
                ..SessionConfig::default()
            }))
        };
        (equip.id, host.id)
    }

    #[test]
    fn importing_a_file_without_sessions_keeps_the_current_ones() {
        let manager = new_shared();
        let mut g = manager.lock().unwrap();
        g.create(None);
        let empty = crate::persistence::scenario_from_json("{}").unwrap();
        assert!(g.import_scenario(empty).is_err());
        assert_eq!(g.list().len(), 1);
    }

    #[test]
    fn restore_snapshot_replaces_sessions() {
        use crate::persistence::{AppPersistState, AppSettings, SessionSnapshot};

        let manager = new_shared();
        {
            let mut g = manager.lock().unwrap();
            g.create(Some(SessionConfig {
                name: "Temp".into(),
                ..SessionConfig::default()
            }));
            assert_eq!(g.list().len(), 1);
            g.restore_snapshot(AppPersistState {
                version: 1,
                settings: AppSettings::default(),
                sessions: vec![
                    SessionSnapshot {
                        id: "e1".into(),
                        config: SessionConfig {
                            name: "Equip".into(),
                            role: Role::Equipment,
                            mode: ConnectionMode::Passive,
                            ..SessionConfig::default()
                        },
                        catalog: MessageCatalog::default(),
                        flows: vec![],
                        vars: HashMap::new(),
                    },
                    SessionSnapshot {
                        id: "h1".into(),
                        config: SessionConfig {
                            name: "Host".into(),
                            role: Role::Host,
                            mode: ConnectionMode::Active,
                            ..SessionConfig::default()
                        },
                        catalog: MessageCatalog::default(),
                        flows: vec![],
                        vars: HashMap::new(),
                    },
                ],
            })
            .unwrap();
            let list = g.list();
            assert_eq!(list.len(), 2);
            assert!(list.iter().any(|s| s.name == "Equip"));
            assert!(list.iter().any(|s| s.name == "Host"));
        }
    }

    #[test]
    fn dual_session_active_passive_select() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();

        assert!(wait_until_selected(&manager, &equip_id, Duration::from_secs(5)));
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn dual_session_s1f1_appears_in_logs() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));
        assert!(wait_until_selected(&manager, &equip_id, Duration::from_secs(5)));

        // Host → Equip S1F1 without W-bit (no T3 wait; M5 will auto-reply later).
        SessionManager::send_data(
            &manager,
            &host_id,
            1,
            1,
            false,
            Secs2::list_empty(),
        )
        .unwrap();

        // Allow pass-through / recv path to settle.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut ok = false;
        let mut last_dump = String::new();
        while std::time::Instant::now() < deadline {
            let g = manager.lock().unwrap();
            let host_tx = g.session_ref(&host_id).unwrap().logs.count_data_sf(1, 1);
            let equip_rx = g.session_ref(&equip_id).unwrap().logs.count_data_sf(1, 1);
            last_dump = format!(
                "host={:?} equip={:?}",
                g.session_ref(&host_id)
                    .unwrap()
                    .logs
                    .entries()
                    .iter()
                    .map(|e| format!("{:?}:{}", e.direction, e.summary))
                    .collect::<Vec<_>>(),
                g.session_ref(&equip_id)
                    .unwrap()
                    .logs
                    .entries()
                    .iter()
                    .map(|e| format!("{:?}:{}", e.direction, e.summary))
                    .collect::<Vec<_>>()
            );
            if host_tx >= 1 && equip_rx >= 1 {
                let host_has_tx = g
                    .session_ref(&host_id)
                    .unwrap()
                    .logs
                    .entries()
                    .iter()
                    .any(|e| {
                        e.direction == LogDirection::Tx
                            && e.stream == Some(1)
                            && e.function == Some(1)
                    });
                let equip_has_rx = g
                    .session_ref(&equip_id)
                    .unwrap()
                    .logs
                    .entries()
                    .iter()
                    .any(|e| {
                        e.direction == LogDirection::Rx
                            && e.stream == Some(1)
                            && e.function == Some(1)
                    });
                if host_has_tx && equip_has_rx {
                    ok = true;
                    break;
                }
            }
            drop(g);
            thread::sleep(Duration::from_millis(50));
        }
        assert!(ok, "S1F1 not visible as Host Tx and Equip Rx: {last_dump}");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn catalog_auto_reply_s1f13() {
        use crate::catalog::PrefabMessage;
        use uuid::Uuid;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        // Equip catalog: S1F13 AR + S1F14 body
        {
            let mut g = manager.lock().unwrap();
            g.set_catalog(
                &equip_id,
                MessageCatalog {
                    source: "test".into(),
                    messages: vec![
                        PrefabMessage {
                            id: Uuid::new_v4().to_string(),
                            message_name: "ConnectEquip".into(),
                            description: "Establish".into(),
                            pair_name: "S1F13".into(),
                            stream: 1,
                            function: 13,
                            direction: "H->E".into(),
                            wait: true,
                            auto_reply: true,
                            no_logging: false,
                            body_sml: String::new(),
                            body_tree: vec![],
                        },
                        PrefabMessage {
                            id: Uuid::new_v4().to_string(),
                            message_name: "EquipConnected".into(),
                            description: "Establish".into(),
                            pair_name: "S1F13".into(),
                            stream: 1,
                            function: 14,
                            direction: "H<-E".into(),
                            wait: false,
                            auto_reply: false,
                            no_logging: false,
                            body_sml: r#"<L <B 0x00> <L <A "SECS-SIM"> <A "0.1.0"> >>"#.into(),
                            body_tree: vec![],
                        },
                    ],
                },
            )
            .unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        let res = SessionManager::send_sml(&manager, &host_id, "S1F13 W.").unwrap();
        let reply = res.reply.expect("S1F14");
        assert_eq!((reply.stream, reply.function), (1, 14));

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn send_sml_primary_and_logs() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        // Invalid SML rejected with clear error.
        let err = SessionManager::send_sml(&manager, &host_id, "S1F1 W").unwrap_err();
        assert!(err.to_string().contains("SML"), "{err}");

        // Full SML primary (no W — peer has no auto-reply yet).
        let res = SessionManager::send_sml(
            &manager,
            &host_id,
            r#"S2F17 <A "20260806120000">."#,
        )
        .unwrap();
        assert_eq!(res.stream, 2);
        assert_eq!(res.function, 17);
        assert!(!res.wbit);
        assert!(res.reply.is_none());

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut ok = false;
        while std::time::Instant::now() < deadline {
            let g = manager.lock().unwrap();
            let host_tx = g.session_ref(&host_id).unwrap().logs.count_data_sf(2, 17);
            let equip_rx = g.session_ref(&equip_id).unwrap().logs.count_data_sf(2, 17);
            if host_tx >= 1 && equip_rx >= 1 {
                ok = true;
                break;
            }
            drop(g);
            thread::sleep(Duration::from_millis(50));
        }
        assert!(ok, "S2F17 SML send not visible in Tx/Rx logs");

        // "Copy SML" from the log sends the very same message again.
        let received = |m: &SharedSessionManager| -> Vec<(Option<String>, Option<String>)> {
            let g = m.lock().unwrap();
            let log = g.get_logs(&equip_id).unwrap();
            log.into_iter()
                .filter(|e| e.stream == Some(2) && e.function == Some(17))
                .map(|e| (e.source, e.sml))
                .collect()
        };
        let text = r#"S2F17 <L <B 0x10 0xFF> <U4 1 2> <A "say " 0x22 "hi" 0x22>>."#;
        SessionManager::send_sml(&manager, &host_id, text).unwrap();
        let wait_for = |n: usize| {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while received(&manager).len() < n && std::time::Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
            }
        };
        wait_for(2);
        let copied = received(&manager)[1].0.clone().expect("copyable SML");
        SessionManager::send_sml(&manager, &host_id, &copied).unwrap();
        wait_for(3);
        let all = received(&manager);
        assert_eq!(all[2], all[1], "{copied}");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    /// Host sends S6F11 W (no Equip AutoReply). Equip manually sends S6F12
    /// which must reuse the primary system-bytes so Host's T3 waiter completes.
    #[test]
    fn host_s6f11_manual_s6f12_reply() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        let (s6f11_body, s6f12_body) = {
            let g = manager.lock().unwrap();
            let cat = g.get_catalog(&host_id).unwrap();
            let p = cat
                .messages
                .iter()
                .find(|m| m.stream == 6 && m.function == 11)
                .expect("default.SMD S6F11");
            let r = cat
                .messages
                .iter()
                .find(|m| m.stream == 6 && m.function == 12)
                .expect("default.SMD S6F12");
            (p.body_secs2().unwrap(), r.body_secs2().unwrap())
        };

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        let mgr = Arc::clone(&manager);
        let hid = host_id.clone();
        let waiter = thread::spawn(move || {
            SessionManager::send_data(&mgr, &hid, 6, 11, true, s6f11_body)
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut saw_rx = false;
        while std::time::Instant::now() < deadline {
            let g = manager.lock().unwrap();
            if g.session_ref(&equip_id)
                .unwrap()
                .logs
                .count_data_sf(6, 11)
                >= 1
            {
                saw_rx = true;
                break;
            }
            drop(g);
            thread::sleep(Duration::from_millis(30));
        }
        assert!(saw_rx, "Equip did not receive S6F11");

        SessionManager::send_data(&manager, &equip_id, 6, 12, false, s6f12_body)
            .expect("manual S6F12");

        let reply = waiter
            .join()
            .expect("send thread")
            .expect("Host T3")
            .expect("S6F12 reply");
        assert_eq!((reply.get_stream(), reply.get_function()), (6, 12));

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn unanswered_primary_is_a_reply_timeout() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);
        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        // S1F3 has no AutoReply, so the host's T3 expires.
        let err = SessionManager::send_data(&manager, &host_id, 1, 3, true, secs4rs::secs2::Secs2::list_empty())
            .unwrap_err();
        assert!(matches!(err, crate::error::AppError::ReplyTimeout(_)), "{err}");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    fn wait_data_sf(manager: &SharedSessionManager, id: &str, stream: u8, function: u8) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let g = manager.lock().unwrap();
            if g.session_ref(id).unwrap().logs.count_data_sf(stream, function) >= 1 {
                return true;
            }
            drop(g);
            thread::sleep(Duration::from_millis(40));
        }
        false
    }

    fn wait_flow_idle(manager: &SharedSessionManager, id: &str, flow_id: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        let mut saw_run = false;
        while std::time::Instant::now() < deadline {
            let running = SessionManager::flow_running(manager, id, flow_id);
            if running {
                saw_run = true;
            } else if saw_run {
                return;
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    fn parse_flow(v: serde_json::Value) -> crate::flow::Flow {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn flow_linear_send_s1f13() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            g.set_flows(
                &host_id,
                vec![parse_flow(serde_json::json!({
                    "id": "lin",
                    "name": "lin",
                    "enabled": true,
                    "nodes": [
                        {"id":"t1","type":"trigger","position":{"x":0,"y":0},"data":{"kind":"manual"}},
                        {"id":"s13","type":"send","position":{"x":0,"y":80},"data":{"stream":1,"function":13,"direction":"H->E"}}
                    ],
                    "edges": [{"id":"e1","source":"t1","target":"s13"}]
                }))],
            )
            .unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        SessionManager::flow_run(&manager, &host_id, "lin").unwrap();
        wait_flow_idle(&manager, &host_id, "lin");
        assert!(wait_data_sf(&manager, &host_id, 1, 13), "Host did not send S1F13");
        assert!(wait_data_sf(&manager, &equip_id, 1, 13), "Equip did not recv S1F13");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn flow_branch_ack_then_s1f17() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            g.set_flows(
                &host_id,
                vec![parse_flow(serde_json::json!({
                    "id": "online",
                    "name": "online",
                    "enabled": true,
                    "nodes": [
                        {"id":"t1","type":"trigger","position":{"x":0,"y":0},"data":{"kind":"manual"}},
                        {"id":"s13","type":"send","position":{"x":0,"y":80},"data":{"stream":1,"function":13,"direction":"H->E"}},
                        {"id":"br","type":"branch","position":{"x":0,"y":160},"data":{
                            "combinator":"and",
                            "clauses":[{"field":"ack","op":"eq","value":"0"}]
                        }},
                        {"id":"s17","type":"send","position":{"x":0,"y":240},"data":{"stream":1,"function":17,"direction":"H->E"}}
                    ],
                    "edges": [
                        {"id":"e1","source":"t1","target":"s13"},
                        {"id":"e2","source":"s13","target":"br"},
                        {"id":"e3","source":"br","sourceHandle":"then","target":"s17"}
                    ]
                }))],
            )
            .unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        SessionManager::flow_run(&manager, &host_id, "online").unwrap();
        wait_flow_idle(&manager, &host_id, "online");
        assert!(wait_data_sf(&manager, &host_id, 1, 17), "branch then should send S1F17");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn flow_on_inbound_filters_body_then_sends() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            g.set_flows(
                &equip_id,
                vec![parse_flow(serde_json::json!({
                    "id": "alm",
                    "name": "alm",
                    "enabled": true,
                    "nodes": [
                        {"id":"t1","type":"trigger","position":{"x":0,"y":0},"data":{"kind":"onInbound","stream":2,"function":41,"clauses":[
                            {"field":"bodyPath","path":"0","op":"eq","value":"START"}]}},
                        {"id":"s5","type":"send","position":{"x":0,"y":80},"data":{"stream":5,"function":1,"direction":"H<-E",
                            "sets":[{"path":"2","nodeId":"t1","fromPath":"0"},{"path":"1","value":"9"}]}}
                    ],
                    "edges": [{"id":"e1","source":"t1","target":"s5"}]
                }))],
            )
            .unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        SessionManager::send_sml(&manager, &host_id, "S2F41 <L <A \"STOP\"> <L>>.").unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(
            manager.lock().unwrap().session_ref(&equip_id).unwrap().logs.count_data_sf(5, 1),
            0,
            "a body that fails the condition must not trigger"
        );
        SessionManager::send_sml(&manager, &host_id, "S2F41 <L <A \"START\"> <L>>.").unwrap();
        assert!(wait_data_sf(&manager, &equip_id, 5, 1), "onInbound should send S5F1");
        let sent = manager.lock().unwrap().session_ref(&equip_id).unwrap().logs.entries();
        let sml = sent
            .iter()
            .find(|e| e.stream == Some(5) && e.function == Some(1))
            .and_then(|e| e.sml.clone())
            .unwrap();
        assert!(sml.contains("START") && sml.contains("<B[1] 09>"), "copied and fixed fields: {sml}");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    /// Poll until `count` DATA entries of this SxFy are logged.
    fn wait_count(manager: &SharedSessionManager, id: &str, stream: u8, function: u8, count: usize) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let seen = manager.lock().unwrap().session_ref(id).unwrap().logs.count_data_sf(stream, function);
            if seen >= count {
                return true;
            }
            thread::sleep(Duration::from_millis(40));
        }
        false
    }

    fn open_pair_with_flow(flow: serde_json::Value) -> (SharedSessionManager, String, String) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);
        manager.lock().unwrap().set_flows(&equip_id, vec![parse_flow(flow)]).unwrap();
        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));
        (manager, equip_id, host_id)
    }

    /// Two requests arrive while the flow is busy: both are handled, each reply
    /// answering its own primary, so neither host send hits T3.
    #[test]
    fn busy_flow_queues_triggers_and_replies_to_each() {
        let (manager, equip_id, host_id) = open_pair_with_flow(serde_json::json!({
            "id": "q", "name": "q", "enabled": true,
            "nodes": [
                {"id":"t","type":"trigger","data":{"kind":"onInbound","stream":6,"function":11}},
                {"id":"d","type":"delay","data":{"ms":300}},
                {"id":"s","type":"send","data":{"stream":6,"function":12,"direction":"H->E"}}
            ],
            "edges": [{"id":"e1","source":"t","target":"d"},{"id":"e2","source":"d","target":"s"}]
        }));

        let senders: Vec<_> = (0..2)
            .map(|_| {
                let (mgr, hid) = (Arc::clone(&manager), host_id.clone());
                thread::spawn(move || {
                    let body = secs4rs::secs2::Secs2::list_empty();
                    SessionManager::send_data(&mgr, &hid, 6, 11, true, body)
                })
            })
            .collect();
        for sender in senders {
            let reply = sender.join().unwrap().expect("no T3").expect("S6F12");
            assert_eq!((reply.get_stream(), reply.get_function()), (6, 12));
        }

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    /// A burst of unrelated messages does not push the awaited ones out, and a
    /// message for a later wait node survives the earlier wait.
    #[test]
    fn wait_nodes_keep_messages_through_a_burst() {
        let (manager, equip_id, host_id) = open_pair_with_flow(serde_json::json!({
            "id": "w", "name": "w", "enabled": false,
            "nodes": [
                {"id":"t","type":"trigger","data":{"kind":"manual"}},
                {"id":"d","type":"delay","data":{"ms":500}},
                {"id":"a","type":"wait","data":{"stream":6,"function":11,"timeoutMs":3000}},
                {"id":"b","type":"wait","data":{"stream":2,"function":41,"timeoutMs":3000}},
                {"id":"s","type":"send","data":{"stream":5,"function":2,"direction":"H->E"}}
            ],
            "edges": [
                {"id":"e1","source":"t","target":"d"},{"id":"e2","source":"d","target":"a"},
                {"id":"e3","source":"a","target":"b"},{"id":"e4","source":"b","target":"s"}
            ]
        }));
        SessionManager::flow_run(&manager, &equip_id, "w").unwrap();

        for _ in 0..40 {
            SessionManager::send_sml(&manager, &host_id, "S9F1 <L>.").unwrap();
        }
        SessionManager::send_sml(&manager, &host_id, "S2F41 <L>.").unwrap();
        SessionManager::send_sml(&manager, &host_id, "S6F11 <L>.").unwrap();
        assert!(wait_count(&manager, &equip_id, 5, 2, 1), "both waits should be satisfied");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn flow_stop_unblocks_wait() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            g.set_flows(
                &host_id,
                vec![parse_flow(serde_json::json!({
                    "id": "waity",
                    "name": "waity",
                    "enabled": false,
                    "nodes": [
                        {"id":"t1","type":"trigger","position":{"x":0,"y":0},"data":{"kind":"manual"}},
                        {"id":"w1","type":"wait","position":{"x":0,"y":80},"data":{"stream":9,"function":1,"timeoutMs":45000}}
                    ],
                    "edges": [{"id":"e1","source":"t1","target":"w1"}]
                }))],
            )
            .unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        SessionManager::flow_run(&manager, &host_id, "waity").unwrap();
        let start_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !SessionManager::flow_running(&manager, &host_id, "waity") {
            assert!(
                std::time::Instant::now() < start_deadline,
                "flow did not start"
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            SessionManager::running_flow_ids(&manager, &host_id),
            vec!["waity".to_string()]
        );

        SessionManager::flow_stop(&manager, &host_id, "waity").unwrap();
        let idle_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while SessionManager::flow_running(&manager, &host_id, "waity") {
            assert!(
                std::time::Instant::now() < idle_deadline,
                "stop did not unblock wait"
            );
            thread::sleep(Duration::from_millis(20));
        }

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn no_logging_suppresses_matching_messages() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            let mut cat = g.get_catalog(&host_id).unwrap();
            for m in &mut cat.messages {
                if m.stream == 1 && m.function == 1 {
                    m.no_logging = true;
                }
            }
            g.set_catalog(&host_id, cat).unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(120));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        let reply = SessionManager::send_data(&manager, &host_id, 1, 1, true, Secs2::empty())
            .unwrap()
            .expect("S1F2 reply");
        assert_eq!((reply.get_stream(), reply.get_function()), (1, 2));

        let host_logs = manager.lock().unwrap().get_logs(&host_id).unwrap();
        assert!(
            !host_logs.iter().any(|e| e.stream == Some(1) && e.function == Some(1)),
            "S1F1 with noLogging should not be logged"
        );
        assert!(
            host_logs.iter().any(|e| e.stream == Some(1) && e.function == Some(2)),
            "S1F2 without noLogging should still be logged"
        );

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn manual_linktest_s9fx_ar_delay_and_var_interpolation() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        {
            let mut g = manager.lock().unwrap();
            g.set_vars(
                &equip_id,
                HashMap::from([("mdln".to_string(), "FAB-99".to_string())]),
            )
            .unwrap();
            let mut cat = g.get_catalog(&equip_id).unwrap();
            if let Some(s1f2) = cat
                .messages
                .iter_mut()
                .find(|m| m.stream == 1 && m.function == 2 && m.is_equip_to_host())
            {
                if let Some(root) = s1f2.body_tree.first_mut() {
                    if let Some(first) = root.children.first_mut() {
                        first.value = "{{mdln}}".into();
                    }
                }
            }
            g.set_catalog(&equip_id, cat).unwrap();
        }

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(120));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        // Manual Linktest
        assert!(SessionManager::send_linktest(&manager, &host_id, None).unwrap());

        // Hot-update AR delay and verify variable interpolation + delay
        manager.lock().unwrap().set_ar_delay(&equip_id, 150).unwrap();
        let t0 = std::time::Instant::now();
        let reply = SessionManager::send_data(&manager, &host_id, 1, 1, true, Secs2::empty())
            .unwrap()
            .expect("S1F2");
        assert!(t0.elapsed() >= Duration::from_millis(120));
        assert_eq!(reply.secs2().get_ascii_at(&[0]).unwrap(), "FAB-99");

        // Fault injection: S9F7 from equip -> host
        SessionManager::send_s9(&manager, &equip_id, 7, None, None).unwrap();
        assert!(wait_count(&manager, &host_id, 9, 7, 1), "host should receive S9F7");

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }

    #[test]
    fn duplicate_open_all_close_all_and_sml_to_catalog() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let manager = new_shared();
        let (equip_id, host_id) = seed_pair(&manager, port);

        // Add from SML + export SMD
        {
            let mut g = manager.lock().unwrap();
            let (added, _) = g
                .add_message_from_sml(
                    &host_id,
                    "S2F41 W <L <A \"START\"> <L>>.",
                    Some("tx"),
                    Some("StartCmd".into()),
                )
                .unwrap();
            assert_eq!(added.stream, 2);
            assert_eq!(added.function, 41);
            assert_eq!(added.direction, "H->E");
            assert_eq!(added.message_name, "StartCmd");
            let xml = g.export_smd(&host_id).unwrap();
            assert!(xml.contains("StartCmd"));

            // Duplicate session (close-safe clone)
            let dup = g.duplicate(&equip_id, " Copy").unwrap();
            assert_eq!(dup.name, "Equip Copy");
            // Remove the duplicate before open_all so it doesn't collide on the same passive port
            g.remove(&dup.id).unwrap();
        }

        // Batch open_all opens Passive before Active
        SessionManager::open_all(&manager, None).unwrap();
        assert!(wait_until_selected(&manager, &equip_id, Duration::from_secs(5)));
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        // Batch close_all closes both
        let list = SessionManager::close_all(&manager, None).unwrap();
        assert!(list.iter().all(|s| !s.open));
    }

    #[test]
    fn secs1_tcp_dual_session_s1f13_auto_reply() {
        use crate::session::config::Protocol;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let manager = new_shared();
        let equip_id = {
            let mut g = manager.lock().unwrap();
            g.create(Some(SessionConfig {
                name: "S1-Equip".into(),
                protocol: Protocol::Secs1Tcp,
                role: Role::Equipment,
                mode: ConnectionMode::Passive,
                ip: "127.0.0.1".into(),
                port,
                session_id: 10,
                secs1_master: false,
                t1: 0.5,
                t2: 5.0,
                t3: 5.0,
                t4: 10.0,
                t5: 0.5,
                ..SessionConfig::default()
            }))
            .id
        };
        let host_id = {
            let mut g = manager.lock().unwrap();
            g.create(Some(SessionConfig {
                name: "S1-Host".into(),
                protocol: Protocol::Secs1Tcp,
                role: Role::Host,
                mode: ConnectionMode::Active,
                ip: "127.0.0.1".into(),
                port,
                session_id: 10,
                secs1_master: true,
                t1: 0.5,
                t2: 5.0,
                t3: 5.0,
                t4: 10.0,
                t5: 0.5,
                ..SessionConfig::default()
            }))
            .id
        };

        SessionManager::open_session(&manager, &equip_id, None).unwrap();
        thread::sleep(Duration::from_millis(150));
        SessionManager::open_session(&manager, &host_id, None).unwrap();
        assert!(wait_until_selected(&manager, &equip_id, Duration::from_secs(5)));
        assert!(wait_until_selected(&manager, &host_id, Duration::from_secs(5)));

        let reply = SessionManager::send_data(&manager, &host_id, 1, 13, true, Secs2::list_empty())
            .unwrap()
            .expect("S1F14 over SECS-I TCP");
        assert_eq!((reply.get_stream(), reply.get_function()), (1, 14));
        assert!(wait_count(&manager, &host_id, 1, 14, 1));
        assert!(wait_count(&manager, &equip_id, 1, 13, 1));

        SessionManager::close_session(&manager, &host_id, None).unwrap();
        SessionManager::close_session(&manager, &equip_id, None).unwrap();
    }
}
