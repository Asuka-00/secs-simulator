//! Per-session runtime (HSMS-SS & SECS-I on TCP/IP): config, open/close, state, logging, auto-reply, fault injection.
//! 单会话运行时（HSMS-SS 与 SECS-I on TCP/IP）：配置、打开/关闭、状态、日志、自动应答、异常测试。

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use secs4rs::hsms::{HsmsCommunicateState, HsmsConnectionMode, HsmsMessage};
use secs4rs::hsms_ss::{HsmsSsCommunicator, HsmsSsCommunicatorConfig};
use secs4rs::secs1::Secs1Message;
use secs4rs::secs1_on_tcp_ip::{
    Secs1OnTcpIpCommunicator, Secs1OnTcpIpCommunicatorConfig, Secs1OnTcpIpReceiverCommunicator,
    Secs1OnTcpIpReceiverCommunicatorConfig,
};
use secs4rs::secs2::Secs2;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::catalog::{
    new_shared_catalog, resolve_catalog_auto_reply, MessageCatalog, SharedCatalog,
};
use crate::error::{AppError, AppResult};
use crate::flow::FlowRuntime;
use crate::session::config::{ConnectionMode, Protocol, Role, SessionConfig, DEFAULT_HSMS_PORT};
use crate::session::log::{LogDirection, LogEntry};
use crate::session::SharedSessionManager;

const MAX_PENDING_PRIMARIES: usize = 64;

/// UI / event channel name (single channel, payload carries sessionId).
pub const SESSION_EVENT: &str = "session-event";

/// Shared live session variables (persisted on session + mutated by flows).
pub type SharedVars = Arc<Mutex<HashMap<String, String>>>;

pub fn new_shared_vars(vars: HashMap<String, String>) -> SharedVars {
    Arc::new(Mutex::new(vars))
}

/// Protocol-agnostic wire message (HSMS-SS or SECS-I).
#[derive(Debug, Clone)]
pub enum WireMessage {
    Hsms(HsmsMessage),
    Secs1(Secs1Message),
}

impl WireMessage {
    pub fn is_data_message(&self) -> bool {
        match self {
            WireMessage::Hsms(m) => m.is_data_message(),
            WireMessage::Secs1(_) => true,
        }
    }

    pub fn get_stream(&self) -> i32 {
        match self {
            WireMessage::Hsms(m) => m.get_stream(),
            WireMessage::Secs1(m) => m.get_stream(),
        }
    }

    pub fn get_function(&self) -> i32 {
        match self {
            WireMessage::Hsms(m) => m.get_function(),
            WireMessage::Secs1(m) => m.get_function(),
        }
    }

    pub fn wbit(&self) -> bool {
        match self {
            WireMessage::Hsms(m) => m.wbit(),
            WireMessage::Secs1(m) => m.wbit(),
        }
    }

    pub fn system_bytes_key(&self) -> i64 {
        match self {
            WireMessage::Hsms(m) => m.system_bytes_key(),
            WireMessage::Secs1(m) => {
                let h = m.header10_bytes();
                u32::from_be_bytes([h[6], h[7], h[8], h[9]]) as i64
            }
        }
    }

    pub fn header10_bytes(&self) -> [u8; 10] {
        match self {
            WireMessage::Hsms(m) => m.header10_bytes(),
            WireMessage::Secs1(m) => m.header10_bytes(),
        }
    }

    pub fn secs2(&self) -> &Secs2 {
        match self {
            WireMessage::Hsms(m) => m.secs2(),
            WireMessage::Secs1(m) => m.secs2(),
        }
    }

    pub fn to_log_entry(&self, dir: LogDirection) -> LogEntry {
        match self {
            WireMessage::Hsms(m) => LogEntry::from_hsms(m, dir),
            WireMessage::Secs1(m) => LogEntry::from_secs1(m, dir),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub session_id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hsms: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry: Option<LogEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sx_fy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vars: Option<HashMap<String, String>>,
}

impl SessionEvent {
    fn base(session_id: impl Into<String>, event_type: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            event_type: event_type.into(),
            open: None,
            hsms: None,
            message: None,
            entry: None,
            rule_id: None,
            sx_fy: None,
            flow_id: None,
            node_id: None,
            vars: None,
        }
    }

    pub fn state(session_id: impl Into<String>, open: bool, hsms: impl Into<String>) -> Self {
        Self {
            open: Some(open),
            hsms: Some(hsms.into()),
            ..Self::base(session_id, "state")
        }
    }

    pub fn error(session_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::base(session_id, "error")
        }
    }

    pub fn log(session_id: impl Into<String>, entry: LogEntry) -> Self {
        Self {
            entry: Some(entry),
            ..Self::base(session_id, "log")
        }
    }

    pub fn rule_hit(
        session_id: impl Into<String>,
        rule_id: impl Into<String>,
        sx_fy: impl Into<String>,
    ) -> Self {
        Self {
            rule_id: Some(rule_id.into()),
            sx_fy: Some(sx_fy.into()),
            ..Self::base(session_id, "rule_hit")
        }
    }

    pub fn send_done(session_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::base(session_id, "send_done")
        }
    }

    pub fn flow_progress(
        session_id: impl Into<String>,
        flow_id: impl Into<String>,
        node_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            flow_id: Some(flow_id.into()),
            node_id: Some(node_id.into()),
            message: Some(message.into()),
            ..Self::base(session_id, "flow_progress")
        }
    }

    /// One run ended in an error at `node_id`.
    pub fn flow_failed(
        session_id: impl Into<String>,
        flow_id: impl Into<String>,
        node_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            flow_id: Some(flow_id.into()),
            node_id: Some(node_id.into()),
            message: Some(message.into()),
            ..Self::base(session_id, "flow_failed")
        }
    }

    pub fn flow_done(
        session_id: impl Into<String>,
        flow_id: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            flow_id: Some(flow_id.into()),
            message: Some(message.into()),
            ..Self::base(session_id, "flow_done")
        }
    }

    pub fn vars_updated(
        session_id: impl Into<String>,
        vars: HashMap<String, String>,
    ) -> Self {
        Self {
            vars: Some(vars),
            ..Self::base(session_id, "vars_updated")
        }
    }
}

pub fn emit_session_event(app: &Option<AppHandle>, event: SessionEvent) {
    if let Some(app) = app {
        let _ = app.emit(SESSION_EVENT, event);
    }
}

/// Append log entry to session buffer and emit to UI.
pub fn push_log(
    manager: &SharedSessionManager,
    app: &Option<AppHandle>,
    session_id: &str,
    entry: LogEntry,
) {
    if let Ok(mut g) = manager.lock() {
        if let Some(s) = g.session_mut(session_id) {
            s.logs.push(entry.clone());
        } else {
            return;
        }
    } else {
        return;
    }
    emit_session_event(app, SessionEvent::log(session_id, entry));
}

pub fn hsms_state_label(state: HsmsCommunicateState) -> &'static str {
    match state {
        HsmsCommunicateState::NotConnected => "NotConnected",
        HsmsCommunicateState::NotSelected => "NotSelected",
        HsmsCommunicateState::Selected => "Selected",
    }
}

/// Active connects to `cfg.ip` (IP or hostname). Passive binds all interfaces.
pub fn resolve_hsms_socket_addr(cfg: &SessionConfig) -> AppResult<SocketAddr> {
    match cfg.mode {
        ConnectionMode::Active => resolve_active_addr(&cfg.ip, cfg.port),
        ConnectionMode::Passive => {
            let listen = if looks_like_ipv6(&cfg.ip) {
                "::"
            } else {
                "0.0.0.0"
            };
            parse_ip_port(listen, cfg.port)
        }
    }
}

/// This host's LAN IPv4 addresses, for "peer should connect here".
pub fn lan_ipv4s() -> Vec<String> {
    let found = if_addrs::get_if_addrs().unwrap_or_default();
    lan_candidates(found.into_iter().filter_map(|i| match i.addr {
        if_addrs::IfAddr::V4(a) => Some((i.name, a.ip)),
        _ => None,
    }))
}

/// Leaves out what a peer cannot reach: loopback, link-local, tunnel interfaces and the
/// 198.18.0.0/15 range that proxy TUN adapters use (they often own the default route).
fn lan_candidates(found: impl IntoIterator<Item = (String, Ipv4Addr)>) -> Vec<String> {
    const TUNNELS: [&str; 6] = ["utun", "tun", "tap", "ppp", "wg", "ipsec"];
    let mut ips: Vec<Ipv4Addr> = found
        .into_iter()
        .filter(|(name, ip)| {
            let name = name.to_ascii_lowercase();
            !(ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || matches!(ip.octets(), [198, 18 | 19, ..])
                || TUNNELS.iter().any(|t| name.starts_with(t)))
        })
        .map(|(_, ip)| ip)
        .collect();
    ips.sort();
    ips.dedup();
    ips.iter().map(Ipv4Addr::to_string).collect()
}

fn looks_like_ipv6(ip: &str) -> bool {
    ip.contains(':')
}

fn parse_ip_port(ip: &str, port: u16) -> AppResult<SocketAddr> {
    let spec = if ip.contains(':') && !ip.starts_with('[') {
        format!("[{ip}]:{port}")
    } else {
        format!("{ip}:{port}")
    };
    spec.parse()
        .map_err(|e| AppError::Message(format!("invalid ip/port: {e}")))
}

fn resolve_active_addr(host: &str, port: u16) -> AppResult<SocketAddr> {
    let host = host.trim();
    if host.is_empty() {
        return Err(AppError::Message("active ip is empty".into()));
    }
    if let Ok(addr) = parse_ip_port(host, port) {
        if addr.ip().is_unspecified() {
            return Err(AppError::Message(format!(
                "{HSMS_PEER_UNSPECIFIED_CODE}; Active cannot connect to 0.0.0.0/::; set the peer IP"
            )));
        }
        return Ok(addr);
    }
    let spec = format!("{host}:{port}");
    spec.to_socket_addrs()
        .map_err(|e| AppError::Message(format!("cannot resolve {spec}: {e}")))?
        .next()
        .ok_or_else(|| AppError::Message(format!("cannot resolve {spec}")))
}

const HSMS_PORT_IN_USE_CODE: &str = "HSMS_PORT_IN_USE";
const HSMS_PEER_UNSPECIFIED_CODE: &str = "HSMS_PEER_UNSPECIFIED";

fn passive_bind_conflict(addr: SocketAddr) -> AppError {
    let example_port = if addr.port() == DEFAULT_HSMS_PORT {
        DEFAULT_HSMS_PORT.saturating_add(1)
    } else {
        DEFAULT_HSMS_PORT
    };
    AppError::Message(format!(
        "{HSMS_PORT_IN_USE_CODE}|address={}|port={}|suggestedPort={}; open passive failed on {addr}: port {} is already in use; choose another port (for example {example_port}) or stop the process using it",
        addr.ip(),
        addr.port(),
        example_port,
        addr.port()
    ))
}

fn ensure_passive_bind_available(addr: SocketAddr) -> AppResult<()> {
    TcpListener::bind(addr)
        .map(|listener| drop(listener))
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                passive_bind_conflict(addr)
            } else {
                AppError::Message(format!("open passive failed on {addr}: {e}"))
            }
        })
}

fn map_open_error(
    mode: &ConnectionMode,
    addr: SocketAddr,
    error: impl std::fmt::Display,
) -> AppError {
    let detail = error.to_string();
    let detail_lower = detail.to_ascii_lowercase();
    let address_in_use =
        detail_lower.contains("address already in use") || detail_lower.contains("os error 48");
    if matches!(mode, ConnectionMode::Passive) && address_in_use {
        return passive_bind_conflict(addr);
    }
    let kind = match mode {
        ConnectionMode::Active => "active",
        ConnectionMode::Passive => "passive",
    };
    AppError::Message(format!("open {kind} failed on {addr}: {detail}"))
}

/// Build secs4rs HSMS-SS config from simulator session config.
pub fn build_hsms_config(cfg: &SessionConfig) -> AppResult<HsmsSsCommunicatorConfig> {
    let c = HsmsSsCommunicatorConfig::new();

    c.set_session_id(cfg.session_id)
        .map_err(|_| AppError::Message(format!("invalid session id: {}", cfg.session_id)))?;

    c.set_connection_mode(match cfg.mode {
        ConnectionMode::Active => HsmsConnectionMode::Active,
        ConnectionMode::Passive => HsmsConnectionMode::Passive,
    });

    c.set_socket_address(resolve_hsms_socket_addr(cfg)?);

    c.timeout().set_t3(cfg.t3);
    c.timeout().set_t5(cfg.t5);
    c.timeout().set_t6(cfg.t6);
    c.timeout().set_t7(cfg.t7);
    c.timeout().set_t8(cfg.t8);

    c.set_is_equip(matches!(cfg.role, Role::Equipment));

    if cfg.linktest_enabled {
        c.linktest(cfg.linktest_seconds);
    } else {
        c.not_linktest();
    }

    if cfg.rebind_if_passive {
        c.rebind_if_passive(cfg.t5.max(1.0));
    } else {
        c.not_rebind_if_passive();
    }

    Ok(c)
}

fn build_secs1_active_config(cfg: &SessionConfig) -> AppResult<Secs1OnTcpIpCommunicatorConfig> {
    let c = Secs1OnTcpIpCommunicatorConfig::new();
    c.set_device_id(cfg.session_id)
        .map_err(|_| AppError::Message(format!("invalid device id: {}", cfg.session_id)))?;
    c.set_socket_address(resolve_hsms_socket_addr(cfg)?);
    c.timeout().set_t1(cfg.t1);
    c.timeout().set_t2(cfg.t2);
    c.timeout().set_t3(cfg.t3);
    c.timeout().set_t4(cfg.t4);
    c.set_is_equip(matches!(cfg.role, Role::Equipment));
    c.set_is_master(cfg.secs1_master);
    c.set_retry(cfg.secs1_retry);
    c.set_reconnect_enabled(true);
    c.set_reconnect_seconds(cfg.t5.max(0.5));
    Ok(c)
}

fn build_secs1_passive_config(
    cfg: &SessionConfig,
) -> AppResult<Secs1OnTcpIpReceiverCommunicatorConfig> {
    let c = Secs1OnTcpIpReceiverCommunicatorConfig::new();
    c.set_device_id(cfg.session_id)
        .map_err(|_| AppError::Message(format!("invalid device id: {}", cfg.session_id)))?;
    c.set_socket_address(resolve_hsms_socket_addr(cfg)?);
    c.timeout().set_t1(cfg.t1);
    c.timeout().set_t2(cfg.t2);
    c.timeout().set_t3(cfg.t3);
    c.timeout().set_t4(cfg.t4);
    c.set_is_equip(matches!(cfg.role, Role::Equipment));
    c.set_is_master(cfg.secs1_master);
    c.set_retry(cfg.secs1_retry);
    c.set_rebind_seconds(cfg.t5.max(0.5));
    Ok(c)
}

fn should_skip_log(catalog: &SharedCatalog, role: &Role, stream: i32, function: i32, is_tx: bool) -> bool {
    catalog
        .lock()
        .map(|cat| cat.should_suppress_log(role, stream, function, is_tx))
        .unwrap_or(false)
}

fn attach_message_loggers(
    comm: &HsmsSsCommunicator,
    session_id: String,
    role: Role,
    catalog: SharedCatalog,
    manager: SharedSessionManager,
    app: Option<AppHandle>,
) {
    {
        let sid = session_id.clone();
        let mgr = Arc::clone(&manager);
        let app_h = app.clone();
        let cat = Arc::clone(&catalog);
        let r = role.clone();
        comm.pass_through().add_sended(move |msg: &HsmsMessage| {
            if msg.is_data_message()
                && should_skip_log(&cat, &r, msg.get_stream(), msg.get_function(), true)
            {
                return;
            }
            let entry = LogEntry::from_hsms(msg, LogDirection::Tx);
            push_log(&mgr, &app_h, &sid, entry);
        });
    }
    {
        let sid = session_id;
        let mgr = Arc::clone(&manager);
        let app_h = app;
        let cat = catalog;
        let r = role;
        comm.pass_through().add_receive(move |msg: &HsmsMessage| {
            if msg.is_data_message()
                && should_skip_log(&cat, &r, msg.get_stream(), msg.get_function(), false)
            {
                return;
            }
            let entry = LogEntry::from_hsms(msg, LogDirection::Rx);
            push_log(&mgr, &app_h, &sid, entry);
        });
    }
}

fn attach_auto_reply(
    comm: &Arc<HsmsSsCommunicator>,
    session_id: String,
    role: Role,
    catalog: SharedCatalog,
    vars: SharedVars,
    ar_delay_ms: Arc<AtomicU64>,
    pending_primary: Arc<Mutex<Vec<WireMessage>>>,
    manager: SharedSessionManager,
    app: Option<AppHandle>,
    flow_rt: Option<FlowRuntime>,
) {
    let c = Arc::clone(comm);
    let sid = session_id;
    comm.add_hsms_message_receive_listener(move |msg: &HsmsMessage| {
        if !msg.is_data_message() {
            return;
        }
        let sx = format!("S{}F{}", msg.get_stream(), msg.get_function());
        let cat = match catalog.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        let vars_snap = vars.lock().map(|g| g.clone()).unwrap_or_default();
        if let Some((r_stream, r_func, note, body)) = resolve_catalog_auto_reply(
            msg.get_stream(),
            msg.get_function(),
            msg.wbit(),
            &cat,
            &role,
            &vars_snap,
        ) {
            let delay = ar_delay_ms.load(Ordering::Relaxed);
            if delay > 0 {
                let c2 = Arc::clone(&c);
                let primary = msg.clone();
                let mgr2 = Arc::clone(&manager);
                let app2 = app.clone();
                let sid2 = sid.clone();
                let sx2 = sx.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(delay));
                    if c2
                        .send_data_reply(&primary, r_stream, r_func, false, body)
                        .is_ok()
                    {
                        push_log(
                            &mgr2,
                            &app2,
                            &sid2,
                            LogEntry::system(format!("{note} for {sx2} (delayed {delay}ms)")),
                        );
                        emit_session_event(&app2, SessionEvent::rule_hit(&sid2, "catalog", sx2));
                    }
                });
            } else if c
                .send_data_reply(msg, r_stream, r_func, false, body)
                .is_ok()
            {
                push_log(
                    &manager,
                    &app,
                    &sid,
                    LogEntry::system(format!("{note} for {sx}")),
                );
                emit_session_event(&app, SessionEvent::rule_hit(&sid, "catalog", sx));
            }
        } else if msg.wbit() && msg.get_function() % 2 == 1 {
            if let Ok(mut g) = pending_primary.lock() {
                if g.len() >= MAX_PENDING_PRIMARIES {
                    g.remove(0);
                }
                g.push(WireMessage::Hsms(msg.clone()));
            }
        }
        if let Some(rt) = &flow_rt {
            rt.on_inbound(&WireMessage::Hsms(msg.clone()));
        }
    });
}

/// Underlying live protocol transport.
#[derive(Clone)]
pub enum LiveTransport {
    Hsms(Arc<HsmsSsCommunicator>),
    Secs1Active(Arc<Secs1OnTcpIpCommunicator>),
    Secs1Passive(Arc<Secs1OnTcpIpReceiverCommunicator>),
}

impl LiveTransport {
    pub fn hsms_state(&self) -> String {
        match self {
            LiveTransport::Hsms(c) => hsms_state_label(c.hsms_communicate_state()).to_string(),
            LiveTransport::Secs1Active(c) => {
                if c.is_connected() {
                    "Selected".into()
                } else {
                    "NotConnected".into()
                }
            }
            LiveTransport::Secs1Passive(c) => {
                if c.is_connected() {
                    "Selected".into()
                } else {
                    "NotConnected".into()
                }
            }
        }
    }

    pub fn close(&self) {
        match self {
            LiveTransport::Hsms(c) => c.close(),
            LiveTransport::Secs1Active(c) => c.close(),
            LiveTransport::Secs1Passive(c) => c.close(),
        }
    }

    pub fn send_data(
        &self,
        stream: i32,
        function: i32,
        wbit: bool,
        body: Secs2,
    ) -> AppResult<Option<WireMessage>> {
        match self {
            LiveTransport::Hsms(c) => c
                .send_data(stream, function, wbit, body)
                .map(|r| r.map(WireMessage::Hsms))
                .map_err(|e| {
                    let text = format!("send_data failed: {e}");
                    match e {
                        secs4rs::hsms::Error::TimeoutT3 { .. } => AppError::ReplyTimeout(text),
                        _ => AppError::Message(text),
                    }
                }),
            LiveTransport::Secs1Active(c) => c
                .send_data(stream, function, wbit, body)
                .map(|r| r.map(WireMessage::Secs1))
                .map_err(|e| {
                    let text = format!("send_data failed: {e}");
                    match e {
                        secs4rs::secs1::Error::TimeoutT3 => AppError::ReplyTimeout(text),
                        _ => AppError::Message(text),
                    }
                }),
            LiveTransport::Secs1Passive(c) => c
                .send_data(stream, function, wbit, body)
                .map(|r| r.map(WireMessage::Secs1))
                .map_err(|e| {
                    let text = format!("send_data failed: {e}");
                    match e {
                        secs4rs::secs1::Error::TimeoutT3 => AppError::ReplyTimeout(text),
                        _ => AppError::Message(text),
                    }
                }),
        }
    }

    pub fn send_data_reply(
        &self,
        primary: &WireMessage,
        stream: i32,
        function: i32,
        wbit: bool,
        body: Secs2,
    ) -> AppResult<()> {
        match (self, primary) {
            (LiveTransport::Hsms(c), WireMessage::Hsms(p)) => c
                .send_data_reply(p, stream, function, wbit, body)
                .map_err(|e| AppError::Message(format!("send_data_reply failed: {e}"))),
            (LiveTransport::Secs1Active(c), WireMessage::Secs1(p)) => c
                .send_data_reply(p, stream, function, wbit, body)
                .map(|_| ())
                .map_err(|e| AppError::Message(format!("send_data_reply failed: {e}"))),
            (LiveTransport::Secs1Passive(c), WireMessage::Secs1(p)) => c
                .send_data_reply(p, stream, function, wbit, body)
                .map(|_| ())
                .map_err(|e| AppError::Message(format!("send_data_reply failed: {e}"))),
            _ => Err(AppError::Message("protocol mismatch for reply".into())),
        }
    }

    pub fn is_secs1(&self) -> bool {
        !matches!(self, LiveTransport::Hsms(_))
    }
}

/// Live session handle (HSMS-SS or SECS-I TCP).
pub struct SessionRuntime {
    pub transport: LiveTransport,
    pub catalog: SharedCatalog,
    pub vars: SharedVars,
    pub ar_delay_ms: Arc<AtomicU64>,
    pub role: Role,
    pub session_id: String,
    pub app: Option<AppHandle>,
    pub stop: Arc<AtomicBool>,
    /// Inbound W-bit primaries not answered yet, oldest first (for manual / flow secondaries).
    pub pending_primary: Arc<Mutex<Vec<WireMessage>>>,
    /// Last received DATA message header (10 bytes), used by fault-injection S9Fx.
    pub last_inbound_header: Arc<Mutex<Option<[u8; 10]>>>,
}

impl SessionRuntime {
    /// Start background open. `app` may be `None` in unit tests (no UI emit).
    pub fn start(
        session_id: String,
        cfg: &SessionConfig,
        catalog: MessageCatalog,
        vars: SharedVars,
        manager: SharedSessionManager,
        app: Option<AppHandle>,
        flow_rt: Option<FlowRuntime>,
    ) -> AppResult<Self> {
        let sock = resolve_hsms_socket_addr(cfg)?;
        if matches!(cfg.mode, ConnectionMode::Passive) {
            ensure_passive_bind_available(sock)?;
        }
        let catalog = new_shared_catalog(catalog);
        let ar_delay_ms = Arc::new(AtomicU64::new(cfg.ar_delay_ms));
        let role = cfg.role.clone();
        let pending_primary = Arc::new(Mutex::new(Vec::new()));
        let last_inbound_header = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));

        let peers: Vec<String> = match cfg.mode {
            ConnectionMode::Passive => lan_ipv4s()
                .iter()
                .map(|ip| format!("{ip}:{}", cfg.port))
                .collect(),
            ConnectionMode::Active => Vec::new(),
        };
        let peer_hint = if peers.is_empty() {
            String::new()
        } else {
            format!("; peer Active should connect {}", peers.join(" or "))
        };
        let proto_tag = match cfg.protocol {
            Protocol::HsmsSs => "HSMS-SS",
            Protocol::Secs1Tcp => "SECS-I/TCP",
        };
        push_log(
            &manager,
            &app,
            &session_id,
            LogEntry::system(format!(
                "open {proto_tag} {} {} sessionId={} equip={}{peer_hint}",
                match cfg.mode {
                    ConnectionMode::Active => "Active connect",
                    ConnectionMode::Passive => "Passive listen",
                },
                sock,
                cfg.session_id,
                matches!(cfg.role, Role::Equipment)
            )),
        );

        let transport = match cfg.protocol {
            Protocol::HsmsSs => {
                let hsms_cfg = build_hsms_config(cfg)?;
                let comm = Arc::new(HsmsSsCommunicator::new_instance(hsms_cfg));
                attach_message_loggers(
                    &comm,
                    session_id.clone(),
                    role.clone(),
                    Arc::clone(&catalog),
                    Arc::clone(&manager),
                    app.clone(),
                );
                // Record last inbound header for S9Fx fault testing
                {
                    let last_hdr = Arc::clone(&last_inbound_header);
                    comm.add_hsms_message_receive_listener(move |msg: &HsmsMessage| {
                        if msg.is_data_message() {
                            if let Ok(mut g) = last_hdr.lock() {
                                *g = Some(msg.header10_bytes());
                            }
                        }
                    });
                }
                attach_auto_reply(
                    &comm,
                    session_id.clone(),
                    role.clone(),
                    Arc::clone(&catalog),
                    Arc::clone(&vars),
                    Arc::clone(&ar_delay_ms),
                    Arc::clone(&pending_primary),
                    Arc::clone(&manager),
                    app.clone(),
                    flow_rt.clone(),
                );

                {
                    let sid = session_id.clone();
                    let mgr = Arc::clone(&manager);
                    let app_h = app.clone();
                    let fr = flow_rt.clone();
                    comm.communicate_state_prop().add_change_listener(move |st| {
                        let label = hsms_state_label(*st).to_string();
                        let open_flag = {
                            if let Ok(mut g) = mgr.lock() {
                                if let Some(s) = g.session_mut(&sid) {
                                    s.hsms_state = label.clone();
                                    s.open
                                } else {
                                    return;
                                }
                            } else {
                                return;
                            }
                        };
                        emit_session_event(&app_h, SessionEvent::state(&sid, open_flag, &label));
                        if let Some(rt) = &fr {
                            rt.on_hsms(&label);
                        }
                    });
                }

                match cfg.mode {
                    ConnectionMode::Active => {
                        comm.open_active_with_t5_retry()
                            .map_err(|e| map_open_error(&cfg.mode, sock, e))?;
                    }
                    ConnectionMode::Passive => {
                        comm.open_passive_with_rebind()
                            .map_err(|e| map_open_error(&cfg.mode, sock, e))?;
                    }
                }

                let label = hsms_state_label(comm.hsms_communicate_state()).to_string();
                emit_session_event(&app, SessionEvent::state(&session_id, true, &label));

                {
                    let sid = session_id.clone();
                    let mgr = Arc::clone(&manager);
                    let app_h = app.clone();
                    let c = Arc::clone(&comm);
                    let fr = flow_rt.clone();
                    let stop_f = Arc::clone(&stop);
                    thread::spawn(move || {
                        let mut last = String::new();
                        let mut last_err = String::new();
                        while !stop_f.load(Ordering::SeqCst) {
                            let still = {
                                let g = match mgr.lock() {
                                    Ok(g) => g,
                                    Err(_) => break,
                                };
                                matches!(g.session_ref(&sid), Some(s) if s.open)
                            };
                            if !still {
                                break;
                            }

                            if let Some(err) = c.take_last_open_error() {
                                if err != last_err {
                                    last_err = err.clone();
                                    push_log(
                                        &mgr,
                                        &app_h,
                                        &sid,
                                        LogEntry::system(format!("open failed: {err}")),
                                    );
                                }
                            }

                            let label = hsms_state_label(c.hsms_communicate_state()).to_string();
                            if label != last {
                                last = label.clone();
                                if let Ok(mut g) = mgr.lock() {
                                    if let Some(s) = g.session_mut(&sid) {
                                        s.hsms_state = label.clone();
                                    }
                                }
                                emit_session_event(&app_h, SessionEvent::state(&sid, true, &label));
                                if let Some(rt) = &fr {
                                    rt.on_hsms(&label);
                                }
                            }
                            thread::sleep(Duration::from_millis(100));
                        }
                    });
                }

                LiveTransport::Hsms(comm)
            }
            Protocol::Secs1Tcp => {
                let transport = match cfg.mode {
                    ConnectionMode::Active => {
                        let s1_cfg = build_secs1_active_config(cfg)?;
                        let comm = Arc::new(Secs1OnTcpIpCommunicator::new_instance(s1_cfg));
                        comm.open_with_reconnect()
                            .map_err(|e| map_open_error(&cfg.mode, sock, e))?;
                        LiveTransport::Secs1Active(comm)
                    }
                    ConnectionMode::Passive => {
                        let s1_cfg = build_secs1_passive_config(cfg)?;
                        let comm = Arc::new(Secs1OnTcpIpReceiverCommunicator::new_instance(s1_cfg));
                        comm.open_with_rebind()
                            .map_err(|e| map_open_error(&cfg.mode, sock, e))?;
                        LiveTransport::Secs1Passive(comm)
                    }
                };

                let label = transport.hsms_state();
                emit_session_event(&app, SessionEvent::state(&session_id, true, &label));

                // Background state + primary receiver loop for SECS-I
                {
                    let sid = session_id.clone();
                    let mgr = Arc::clone(&manager);
                    let app_h = app.clone();
                    let tr = transport.clone();
                    let cat = Arc::clone(&catalog);
                    let vars_c = Arc::clone(&vars);
                    let delay_c = Arc::clone(&ar_delay_ms);
                    let pending_c = Arc::clone(&pending_primary);
                    let last_hdr_c = Arc::clone(&last_inbound_header);
                    let role_c = role.clone();
                    let fr = flow_rt.clone();
                    let stop_f = Arc::clone(&stop);
                    thread::spawn(move || {
                        let mut last_state = String::new();
                        while !stop_f.load(Ordering::SeqCst) {
                            let state = tr.hsms_state();
                            if state != last_state {
                                last_state = state.clone();
                                if let Ok(mut g) = mgr.lock() {
                                    if let Some(s) = g.session_mut(&sid) {
                                        s.hsms_state = state.clone();
                                    }
                                }
                                emit_session_event(&app_h, SessionEvent::state(&sid, true, &state));
                                if let Some(rt) = &fr {
                                    rt.on_hsms(&state);
                                }
                            }
                            if state != "Selected" {
                                thread::sleep(Duration::from_millis(50));
                                continue;
                            }
                            let polled = match &tr {
                                LiveTransport::Secs1Active(c) => {
                                    c.poll_primary(Duration::from_millis(50))
                                }
                                LiveTransport::Secs1Passive(c) => {
                                    c.poll_primary(Duration::from_millis(50))
                                }
                                LiveTransport::Hsms(_) => break,
                            };
                            let Ok(Some(msg)) = polled else {
                                continue;
                            };
                            let wire = WireMessage::Secs1(msg.clone());
                            if let Ok(mut g) = last_hdr_c.lock() {
                                *g = Some(wire.header10_bytes());
                            }
                            if !should_skip_log(
                                &cat,
                                &role_c,
                                wire.get_stream(),
                                wire.get_function(),
                                false,
                            ) {
                                push_log(&mgr, &app_h, &sid, wire.to_log_entry(LogDirection::Rx));
                            }
                            let sx = format!("S{}F{}", wire.get_stream(), wire.get_function());
                            let cat_snap = cat.lock().map(|g| g.clone()).ok();
                            let vars_snap = vars_c.lock().map(|g| g.clone()).unwrap_or_default();
                            if let Some((r_stream, r_func, note, body)) = cat_snap.and_then(|c| {
                                resolve_catalog_auto_reply(
                                    wire.get_stream(),
                                    wire.get_function(),
                                    wire.wbit(),
                                    &c,
                                    &role_c,
                                    &vars_snap,
                                )
                            }) {
                                let delay = delay_c.load(Ordering::Relaxed);
                                let tr2 = tr.clone();
                                let wire2 = wire.clone();
                                let mgr2 = Arc::clone(&mgr);
                                let app2 = app_h.clone();
                                let sid2 = sid.clone();
                                let cat2 = Arc::clone(&cat);
                                let role2 = role_c.clone();
                                let sx2 = sx.clone();
                                let send_reply = move || {
                                    if delay > 0 {
                                        thread::sleep(Duration::from_millis(delay));
                                    }
                                    if tr2
                                        .send_data_reply(&wire2, r_stream, r_func, false, body.clone())
                                        .is_ok()
                                    {
                                        if !should_skip_log(&cat2, &role2, r_stream, r_func, true) {
                                            push_log(
                                                &mgr2,
                                                &app2,
                                                &sid2,
                                                synthetic_secs1_tx_log(
                                                    r_stream,
                                                    r_func,
                                                    false,
                                                    wire2.system_bytes_key() as u32,
                                                    &body,
                                                ),
                                            );
                                        }
                                        let suffix = if delay > 0 {
                                            format!(" (delayed {delay}ms)")
                                        } else {
                                            String::new()
                                        };
                                        push_log(
                                            &mgr2,
                                            &app2,
                                            &sid2,
                                            LogEntry::system(format!("{note} for {sx2}{suffix}")),
                                        );
                                        emit_session_event(
                                            &app2,
                                            SessionEvent::rule_hit(&sid2, "catalog", sx2),
                                        );
                                    }
                                };
                                if delay > 0 {
                                    thread::spawn(send_reply);
                                } else {
                                    send_reply();
                                }
                            } else if wire.wbit() && wire.get_function() % 2 == 1 {
                                if let Ok(mut g) = pending_c.lock() {
                                    if g.len() >= MAX_PENDING_PRIMARIES {
                                        g.remove(0);
                                    }
                                    g.push(wire.clone());
                                }
                            }
                            if let Some(rt) = &fr {
                                rt.on_inbound(&wire);
                            }
                        }
                    });
                }

                transport
            }
        };

        Ok(Self {
            transport,
            catalog,
            vars,
            ar_delay_ms,
            role,
            session_id,
            app,
            stop,
            pending_primary,
            last_inbound_header,
        })
    }

    /// Take the primary that `function` answers: exactly `to` when the caller knows which
    /// message it handles (None if already answered), otherwise the newest matching one.
    pub fn take_pending_reply(
        &self,
        stream: i32,
        function: i32,
        to: Option<&WireMessage>,
    ) -> Option<WireMessage> {
        let mut g = self.pending_primary.lock().ok()?;
        let index = match to {
            Some(m) => g
                .iter()
                .position(|p| p.system_bytes_key() == m.system_bytes_key()),
            None => g
                .iter()
                .rposition(|p| p.get_stream() == stream && p.get_function() + 1 == function),
        }?;
        Some(g.remove(index))
    }

    pub fn set_ar_delay(&self, ms: u64) {
        self.ar_delay_ms.store(ms, Ordering::Relaxed);
    }

    pub fn close(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.transport.close();
    }

    pub fn hsms_state(&self) -> String {
        self.transport.hsms_state()
    }

    pub fn send_linktest(&self) -> AppResult<bool> {
        match &self.transport {
            LiveTransport::Hsms(c) => c
                .send_linktest()
                .map_err(|e| AppError::Message(format!("linktest failed: {e}"))),
            _ => Err(AppError::Message(
                "Linktest is only supported for HSMS-SS".into(),
            )),
        }
    }

    pub fn separate(&self) -> AppResult<()> {
        match &self.transport {
            LiveTransport::Hsms(c) => c
                .separate()
                .map_err(|e| AppError::Message(format!("separate failed: {e}"))),
            _ => Err(AppError::Message(
                "Separate is only supported for HSMS-SS".into(),
            )),
        }
    }

    pub fn last_header10(&self) -> [u8; 10] {
        self.last_inbound_header
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or([0u8; 10])
    }
}

/// Build a TX log entry for SECS-I (which has no pass-through hook in secs4rs).
pub fn synthetic_secs1_tx_log(
    stream: i32,
    function: i32,
    wbit: bool,
    sys: u32,
    body: &Secs2,
) -> LogEntry {
    let mut hdr = [0u8; 10];
    hdr[2] = (stream as u8) | if wbit { 0x80 } else { 0 };
    hdr[3] = function as u8;
    hdr[6..10].copy_from_slice(&sys.to_be_bytes());
    if let Ok(msg) = Secs1Message::build_data_message(&hdr, body.clone()) {
        return LogEntry::from_secs1(&msg, LogDirection::Tx);
    }
    let w = if wbit { " W" } else { "" };
    LogEntry::system(format!("TX S{stream}F{function}{w}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::config::{ConnectionMode, Role, SessionConfig};

    fn cfg(mode: ConnectionMode, ip: &str, port: u16) -> SessionConfig {
        SessionConfig {
            name: "t".into(),
            role: Role::Equipment,
            mode,
            ip: ip.into(),
            port,
            session_id: 10,
            ..SessionConfig::default()
        }
    }

    #[test]
    fn build_hsms_passive_binds_unspecified_v4() {
        let c = build_hsms_config(&cfg(ConnectionMode::Passive, "127.0.0.1", 5000)).unwrap();
        let addr = c.socket_address().expect("addr");
        assert!(
            addr.ip().is_unspecified(),
            "passive must bind 0.0.0.0, got {addr}"
        );
        assert!(addr.is_ipv4());
        assert_eq!(addr.port(), 5000);
    }

    #[test]
    fn only_addresses_a_peer_can_reach_are_offered() {
        let found = [
            ("lo0", [127, 0, 0, 1]),
            ("utun4", [198, 18, 0, 1]),
            ("Meta", [198, 19, 1, 1]),
            ("utun5", [10, 8, 0, 2]),
            ("en5", [169, 254, 3, 4]),
            ("en1", [192, 168, 1, 20]),
            ("en0", [10, 0, 0, 5]),
        ];
        let found = found.map(|(name, ip)| (name.to_string(), Ipv4Addr::from(ip)));
        assert_eq!(lan_candidates(found), ["10.0.0.5", "192.168.1.20"]);
    }

    #[test]
    fn passive_bind_conflict_is_actionable() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let err = ensure_passive_bind_available(addr).unwrap_err().to_string();
        assert!(err.contains("port"), "missing port in error: {err}");
        assert!(
            err.contains(&addr.port().to_string()),
            "missing address in error: {err}"
        );
        assert!(
            err.contains(HSMS_PORT_IN_USE_CODE),
            "missing stable error code: {err}"
        );
        assert!(
            err.contains("already in use"),
            "missing conflict reason: {err}"
        );
        assert!(
            err.contains("suggestedPort="),
            "missing suggested port: {err}"
        );
    }

    #[test]
    fn build_hsms_passive_ipv6_binds_unspecified() {
        let c = build_hsms_config(&cfg(ConnectionMode::Passive, "::1", 5000)).unwrap();
        let addr = c.socket_address().expect("addr");
        assert!(
            addr.ip().is_unspecified(),
            "passive IPv6 must bind [::], got {addr}"
        );
        assert!(addr.is_ipv6());
        assert_eq!(addr.port(), 5000);
    }

    #[test]
    fn build_hsms_active_keeps_configured_ip() {
        let c = build_hsms_config(&cfg(ConnectionMode::Active, "192.168.1.10", 5000)).unwrap();
        let addr = c.socket_address().expect("addr");
        assert_eq!(addr.to_string(), "192.168.1.10:5000");
    }

    #[test]
    fn build_hsms_active_rejects_unspecified() {
        match build_hsms_config(&cfg(ConnectionMode::Active, "0.0.0.0", 5000)) {
            Ok(_) => panic!("Active 0.0.0.0 must be rejected"),
            Err(err) => assert!(
                err.to_string().contains("0.0.0.0"),
                "expected unspecified reject, got {err}"
            ),
        }
    }

    #[test]
    fn build_hsms_active_resolves_localhost() {
        let addr =
            resolve_hsms_socket_addr(&cfg(ConnectionMode::Active, "localhost", 5000)).unwrap();
        assert!(
            addr.ip().is_loopback(),
            "localhost should be loopback, got {addr}"
        );
        assert_eq!(addr.port(), 5000);
    }

    #[test]
    fn build_secs1_configs_succeed() {
        let mut c = cfg(ConnectionMode::Passive, "127.0.0.1", 5010);
        c.protocol = Protocol::Secs1Tcp;
        c.t1 = 0.5;
        c.t2 = 10.0;
        c.t4 = 45.0;
        c.secs1_retry = 3;
        let p = build_secs1_passive_config(&c).unwrap();
        assert_eq!(p.device_id(), 10);
        assert_eq!(p.retry(), 3);
        c.mode = ConnectionMode::Active;
        c.secs1_master = true;
        let a = build_secs1_active_config(&c).unwrap();
        assert!(a.is_master());
    }
}
