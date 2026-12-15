//! Live per-session flow scheduler (interval / inbound / Selected / manual).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::catalog::MessageCatalog;
use crate::error::{AppError, AppResult};
use crate::session::config::{ClockType, Role};
use crate::session::log::LogEntry;
use crate::session::runtime::{
    emit_session_event, push_log, SessionEvent, SharedVars, WireMessage,
};
use crate::session::{SessionManager, SharedSessionManager};

use super::eval::{eval_trigger, NodeResult};
use super::model::{Flow, SendData, WaitData};
use super::walk::walk;

const MAX_QUEUED: usize = 100;
const MAX_INBOX: usize = 1000;

/// Received messages a run's wait nodes have not consumed yet, oldest first.
type Inbox = Arc<Mutex<VecDeque<WireMessage>>>;

struct RunHandle {
    stop: Arc<AtomicBool>,
    inbox: Inbox,
    /// SxFy the flow waits for; nothing else enters the inbox.
    waits: Vec<(i32, i32)>,
    /// Inbound triggers that arrived while running; run one after another.
    queued: VecDeque<WireMessage>,
}

fn waits_of(flow: &Flow) -> Vec<(i32, i32)> {
    flow.nodes
        .iter()
        .filter(|n| n.node_type == "wait")
        .filter_map(|n| n.parse::<WaitData>().ok())
        .map(|w| (w.stream, w.function))
        .collect()
}

#[derive(Clone)]
pub struct FlowRuntime {
    session_id: String,
    manager: SharedSessionManager,
    app: Option<AppHandle>,
    stop: Arc<AtomicBool>,
    flows: Arc<Mutex<Vec<Flow>>>,
    vars: SharedVars,
    running: Arc<Mutex<HashMap<String, RunHandle>>>,
    last_hsms: Arc<Mutex<String>>,
}

impl FlowRuntime {
    pub fn new(
        session_id: impl Into<String>,
        flows: Vec<Flow>,
        vars: SharedVars,
        manager: SharedSessionManager,
        app: Option<AppHandle>,
    ) -> Self {
        let rt = Self {
            session_id: session_id.into(),
            manager,
            app,
            stop: Arc::new(AtomicBool::new(false)),
            flows: Arc::new(Mutex::new(flows)),
            vars,
            running: Arc::new(Mutex::new(HashMap::new())),
            last_hsms: Arc::new(Mutex::new(String::new())),
        };
        rt.spawn_interval();
        rt
    }

    pub fn set_flows(&self, flows: Vec<Flow>) {
        if let Ok(mut g) = self.flows.lock() {
            *g = flows;
        }
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut g) = self.running.lock() {
            for h in g.values() {
                h.stop.store(true, Ordering::SeqCst);
            }
            g.clear();
        }
    }

    pub fn is_running(&self, flow_id: &str) -> bool {
        self.running
            .lock()
            .map(|g| g.contains_key(flow_id))
            .unwrap_or(false)
    }

    pub fn running_ids(&self) -> Vec<String> {
        self.running
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn stop_flow(&self, flow_id: &str) {
        if let Ok(mut g) = self.running.lock() {
            if let Some(h) = g.get_mut(flow_id) {
                h.stop.store(true, Ordering::SeqCst);
                h.queued.clear();
            }
        }
    }

    pub fn on_hsms(&self, label: &str) {
        let prev = {
            let Ok(mut g) = self.last_hsms.lock() else {
                return;
            };
            let prev = g.clone();
            *g = label.to_string();
            prev
        };
        if label == "Selected" && prev != "Selected" {
            let flows = self.flows_snapshot();
            for f in flows {
                if f.enabled && f.trigger_data().is_some_and(|t| t.kind == "onSelected") {
                    let _ = self.start_inner(&f.id, None, false);
                }
            }
        }
    }

    pub fn on_inbound(&self, msg: &WireMessage) {
        if !msg.is_data_message() {
            return;
        }
        let stream = msg.get_stream();
        let function = msg.get_function();
        if let Ok(g) = self.running.lock() {
            for h in g.values().filter(|h| h.waits.contains(&(stream, function))) {
                if let Ok(mut inbox) = h.inbox.lock() {
                    if inbox.len() >= MAX_INBOX {
                        inbox.pop_front();
                    }
                    inbox.push_back(msg.clone());
                }
            }
        }
        let received = NodeResult::from_wire(msg);
        let vars_snap = self.vars.lock().map(|g| g.clone()).unwrap_or_default();
        for f in self.flows_snapshot() {
            if !f.enabled || !f.matches_inbound(stream, function) {
                continue;
            }
            let Some(t) = f.trigger_data() else {
                continue;
            };
            let (hit, why) = eval_trigger(&t.combinator, &t.clauses, &received, &vars_snap);
            if hit {
                let _ = self.start_inner(&f.id, Some(msg.clone()), false);
            } else {
                // otherwise a flow that stays quiet gives no clue why
                push_log(
                    &self.manager,
                    &self.app,
                    &self.session_id,
                    LogEntry::system(format!("flow `{}` not triggered: {why}", f.name)),
                );
            }
        }
    }

    pub fn start_manual(&self, flow_id: &str) -> AppResult<()> {
        self.start_inner(flow_id, None, true)
    }

    fn flows_snapshot(&self) -> Vec<Flow> {
        self.flows.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn log(&self, line: String) {
        push_log(&self.manager, &self.app, &self.session_id, LogEntry::system(line));
    }

    /// `start` is the inbound message that triggered the run, if any.
    fn start_inner(
        &self,
        flow_id: &str,
        start: Option<WireMessage>,
        fail_if_running: bool,
    ) -> AppResult<()> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(AppError::Message("session closed".into()));
        }
        let flow = self
            .flows_snapshot()
            .into_iter()
            .find(|f| f.id == flow_id)
            .ok_or_else(|| AppError::Message(format!("flow not found: {flow_id}")))?;

        let inbox: Inbox = Arc::default();
        let run_stop = Arc::new(AtomicBool::new(false));
        let busy = {
            let mut g = self
                .running
                .lock()
                .map_err(|e| AppError::Message(e.to_string()))?;
            match g.get_mut(flow_id) {
                Some(h) => {
                    if fail_if_running {
                        return Err(AppError::Message("flow already running".into()));
                    }
                    // timer and Selected ticks are skipped; only messages must not be lost
                    let Some(msg) = start.clone() else {
                        return Ok(());
                    };
                    if h.queued.len() < MAX_QUEUED {
                        h.queued.push_back(msg);
                        Some(format!("busy, trigger queued ({})", h.queued.len()))
                    } else {
                        Some(format!("queue full ({MAX_QUEUED}), trigger dropped"))
                    }
                }
                None => {
                    g.insert(
                        flow_id.to_string(),
                        RunHandle {
                            stop: Arc::clone(&run_stop),
                            inbox: Arc::clone(&inbox),
                            waits: waits_of(&flow),
                            queued: VecDeque::new(),
                        },
                    );
                    None
                }
            }
        };
        // logged outside the lock: push_log takes the manager lock
        if let Some(note) = busy {
            self.log(format!("flow `{}` {note}", flow.name));
            return Ok(());
        }

        let rt = self.clone();
        thread::spawn(move || rt.run_queue(flow, start, inbox, run_stop));
        Ok(())
    }

    /// Run the flow, then once more for every trigger queued meanwhile.
    fn run_queue(
        &self,
        mut flow: Flow,
        mut start: Option<WireMessage>,
        inbox: Inbox,
        run_stop: Arc<AtomicBool>,
    ) {
        let fid = flow.id.clone();
        loop {
            let status = self.run_once(&flow, start, &inbox, &run_stop);
            match self.next_queued(&fid, &run_stop) {
                Some((next, msg)) => {
                    flow = next;
                    start = Some(msg);
                }
                None => {
                    emit_session_event(
                        &self.app,
                        SessionEvent::flow_done(&self.session_id, &fid, &status),
                    );
                    return;
                }
            }
        }
    }

    /// Pop the next trigger, or release the flow; one lock so none slips in between.
    fn next_queued(&self, flow_id: &str, run_stop: &AtomicBool) -> Option<(Flow, WireMessage)> {
        // re-read: the flow may have been edited, disabled or deleted while running
        let flow = self
            .flows_snapshot()
            .into_iter()
            .find(|f| f.id == flow_id && f.enabled);
        let mut g = self.running.lock().ok()?;
        let handle = g.get_mut(flow_id)?;
        let stopped = self.stop.load(Ordering::SeqCst) || run_stop.load(Ordering::SeqCst);
        if let (false, Some(flow)) = (stopped, flow) {
            if let Some(msg) = handle.queued.pop_front() {
                handle.waits = waits_of(&flow);
                if let Ok(mut inbox) = handle.inbox.lock() {
                    inbox.clear();
                }
                return Some((flow, msg));
            }
        }
        g.remove(flow_id);
        None
    }

    /// One walk; returns "ok" or the error text.
    fn run_once(
        &self,
        flow: &Flow,
        start: Option<WireMessage>,
        inbox: &Inbox,
        run_stop: &Arc<AtomicBool>,
    ) -> String {
        let mgr = Arc::clone(&self.manager);
        let sid = self.session_id.clone();
        let global_stop = &self.stop;
        let name = flow.name.clone();
        self.log(format!("flow `{name}` start"));

        // primaries this run is handling, so its secondaries answer the right one
        let received = RefCell::new(start.iter().cloned().collect::<Vec<_>>());
        // the node a failure happened at
        let current = RefCell::new(String::new());
        let mut vars_local = self.vars.lock().map(|g| g.clone()).unwrap_or_default();
        let result = walk(
            flow,
            start.as_ref().map(NodeResult::from_wire),
            &mut vars_local,
            |updated| {
                if let Ok(mut g) = self.vars.lock() {
                    *g = updated.clone();
                }
                if let Ok(mut m) = self.manager.lock() {
                    if let Some(s) = m.session_mut(&self.session_id) {
                        s.vars = updated.clone();
                    }
                }
                emit_session_event(
                    &self.app,
                    SessionEvent::vars_updated(&self.session_id, updated.clone()),
                );
            },
            |data, vars_snap| {
                let handled = received.borrow().clone();
                send_until_stop(
                    &mgr,
                    &sid,
                    data,
                    vars_snap,
                    handled,
                    inbox,
                    global_stop,
                    run_stop,
                )
            },
            |wd| {
                let msg = wait_inbound(inbox, wd, global_stop, run_stop)?;
                let result = NodeResult::from_wire(&msg);
                received.borrow_mut().push(msg);
                Ok(result)
            },
            |ms| delay_ms(ms, global_stop, run_stop),
            || global_stop.load(Ordering::SeqCst) || run_stop.load(Ordering::SeqCst),
            |node_id, status| {
                if status == "running" {
                    *current.borrow_mut() = node_id.to_string();
                }
                emit_session_event(
                    &self.app,
                    SessionEvent::flow_progress(&self.session_id, &flow.id, node_id, status),
                );
            },
            |line| self.log(format!("flow `{name}` {line}")),
        );

        let status = match result {
            Ok(()) => "ok".to_string(),
            Err(e) => e.to_string(),
        };
        // stopping is the user's choice, not a failure to point at
        let stopped = global_stop.load(Ordering::SeqCst) || run_stop.load(Ordering::SeqCst);
        if status != "ok" && !stopped {
            emit_session_event(
                &self.app,
                SessionEvent::flow_failed(&self.session_id, &flow.id, current.borrow().as_str(), &status),
            );
        }
        let shown = if status == "ok" { "done" } else { status.as_str() };
        self.log(format!("flow `{name}` {shown}"));
        status
    }

    fn spawn_interval(&self) {
        let stop = Arc::clone(&self.stop);
        let flows = Arc::clone(&self.flows);
        let rt = self.clone();
        thread::spawn(move || {
            let mut last: HashMap<String, Instant> = HashMap::new();
            while !stop.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(200));
                let list = flows.lock().map(|g| g.clone()).unwrap_or_default();
                for f in list {
                    if !f.enabled {
                        continue;
                    }
                    let Some(t) = f.trigger_data() else {
                        continue;
                    };
                    if t.kind != "interval" {
                        continue;
                    }
                    let iv = t.interval_ms.unwrap_or(5_000).max(200);
                    match last.get(&f.id) {
                        None => {
                            last.insert(f.id.clone(), Instant::now());
                        }
                        Some(at) if at.elapsed().as_millis() as u64 >= iv => {
                            last.insert(f.id.clone(), Instant::now());
                            let _ = rt.start_inner(&f.id, None, false);
                        }
                        Some(_) => {}
                    }
                }
            }
        });
    }
}

fn delay_ms(ms: u64, global: &AtomicBool, run: &AtomicBool) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        if global.load(Ordering::SeqCst) || run.load(Ordering::SeqCst) {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        thread::sleep(left.min(Duration::from_millis(50)));
    }
}

fn wait_inbound(
    inbox: &Inbox,
    wd: &WaitData,
    global: &AtomicBool,
    run: &AtomicBool,
) -> AppResult<WireMessage> {
    let deadline = Instant::now() + Duration::from_millis(wd.timeout_ms.max(1));
    loop {
        if global.load(Ordering::SeqCst) || run.load(Ordering::SeqCst) {
            return Err(AppError::Message("flow stopped".into()));
        }
        // other SxFy stay for later wait nodes
        if let Ok(mut g) = inbox.lock() {
            let found = g
                .iter()
                .position(|m| m.get_stream() == wd.stream && m.get_function() == wd.function);
            if let Some(msg) = found.and_then(|i| g.remove(i)) {
                return Ok(msg);
            }
        }
        if Instant::now() >= deadline {
            return Err(AppError::ReplyTimeout(format!(
                "wait S{}F{} timeout",
                wd.stream, wd.function
            )));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// SEMI E30 clock text: A16 `YYYYMMDDhhmmsscc`, A12 `YYMMDDhhmmss`.
fn clock_text(clock: &ClockType, at: chrono::NaiveDateTime) -> String {
    match clock {
        ClockType::A12 => at.format("%y%m%d%H%M%S").to_string(),
        ClockType::A16 => {
            let hundredths = at.and_utc().timestamp_subsec_millis() / 10;
            format!("{}{hundredths:02}", at.format("%Y%m%d%H%M%S"))
        }
    }
}

fn dir_norm(s: &str) -> String {
    s.replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace(' ', "")
}

fn resolve_send(cat: &MessageCatalog, role: &Role, data: &SendData) -> AppResult<crate::catalog::PrefabMessage> {
    if let Some(id) = data.message_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some(m) = cat.get(id) {
            return Ok(m.clone());
        }
    }
    let stream = data
        .stream
        .ok_or_else(|| AppError::Message("send node missing stream".into()))?;
    let function = data
        .function
        .ok_or_else(|| AppError::Message("send node missing function".into()))?;
    let dir = data.direction.as_deref().unwrap_or("");
    let found = cat
        .messages
        .iter()
        .find(|m| {
            m.stream == stream
                && m.function == function
                && !dir.is_empty()
                && dir_norm(&m.direction) == dir_norm(dir)
        })
        .or_else(|| {
            cat.messages
                .iter()
                .find(|m| m.stream == stream && m.function == function && m.is_outbound_for(role))
        })
        .or_else(|| {
            cat.messages
                .iter()
                .find(|m| m.stream == stream && m.function == function)
        });
    found
        .cloned()
        .ok_or_else(|| AppError::Message(format!("catalog has no S{stream}F{function}")))
}

fn send_until_stop(
    manager: &SharedSessionManager,
    session_id: &str,
    data: &SendData,
    vars: &HashMap<String, String>,
    handled: Vec<WireMessage>,
    inbox: &Inbox,
    global: &AtomicBool,
    run: &AtomicBool,
) -> AppResult<Option<NodeResult>> {
    let (tx, rx) = sync_channel(1);
    let mgr = Arc::clone(manager);
    let sid = session_id.to_string();
    let data = data.clone();
    let vars = vars.clone();
    let inbox = Arc::clone(inbox);
    thread::spawn(move || {
        let _ = tx.send(resolve_and_send(&mgr, &sid, &data, &vars, &handled, &inbox));
    });
    loop {
        if global.load(Ordering::SeqCst) || run.load(Ordering::SeqCst) {
            return Err(AppError::Message("flow stopped".into()));
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(r) => return r,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(AppError::Message("flow stopped".into()));
            }
        }
    }
}

fn resolve_and_send(
    manager: &SharedSessionManager,
    session_id: &str,
    data: &SendData,
    vars: &HashMap<String, String>,
    handled: &[WireMessage],
    inbox: &Inbox,
) -> AppResult<Option<NodeResult>> {
    // only the message being sent is copied out, not the whole catalog
    let (msg, clock) = {
        let g = manager
            .lock()
            .map_err(|e| AppError::Message(e.to_string()))?;
        let s = g
            .session_ref(session_id)
            .ok_or_else(|| AppError::Message("session not found".into()))?;
        (
            resolve_send(&s.catalog, &s.config.role, data)?,
            s.config.clock_type.clone(),
        )
    };
    let now = clock_text(&clock, chrono::Local::now().naive_local());
    let values: Vec<(&str, &str)> = data
        .sets
        .iter()
        .map(|s| (s.path.as_str(), if s.now { now.as_str() } else { s.value.as_str() }))
        .collect();
    let body = msg.body_secs2_with_vars(&values, vars)?;
    let stream = msg.stream;
    let function = msg.function;
    let wbit = msg.wait;
    // A new request: what arrived earlier cannot be its follow-up, so later waits skip it.
    // shortcut: also drops follow-ups of an earlier request; track per request if flows need that.
    if wbit && function % 2 == 1 {
        if let Ok(mut g) = inbox.lock() {
            g.clear();
        }
    }
    let to = handled
        .iter()
        .rev()
        .find(|p| p.get_stream() == stream && p.get_function() + 1 == function);
    // Only a reply is judgeable; without one, branches must not read our own body.
    let reply =
        SessionManager::send_data_to(manager, session_id, stream, function, wbit, body, to)?;
    Ok(reply.map(|r| NodeResult::from_wire(&r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_text_matches_both_formats() {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 3, 5)
            .and_then(|d| d.and_hms_milli_opt(7, 8, 9, 45))
            .unwrap();
        assert_eq!(clock_text(&ClockType::A16, at), "2026030507080904");
        assert_eq!(clock_text(&ClockType::A12, at), "260305070809");
    }
}
