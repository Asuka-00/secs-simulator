//! 面向大量 HSMS-SS 连接的事件驱动服务器。
//! Event-driven HSMS-SS server for high connection counts.
//!
//! 每条连接只保留协议状态和可复用缓冲区。socket 读写由单个 event loop
//! 负责，应用层工作通过有界事件队列交给调用方处理。
//! Each connection keeps protocol state and reusable buffers. Socket I/O is
//! handled by one event loop, while application work is delivered through a
//! bounded event queue.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crossbeam_channel::{self, Receiver, Sender, TryRecvError, TrySendError};
use mio::net::{TcpListener, TcpStream};
use mio::{Events, Interest, Poll, Token, Waker};
use socket2::{Domain, Protocol, Socket, Type};

use super::builder::{
    build_deselect_response, build_linktest_response, build_reject_request, build_select_response,
};
use super::error::{Error, Result};
use super::message::HsmsMessage;
use super::message_type::HsmsMessageType;
use super::status::{DeselectStatus, RejectReason, SelectStatus};
use super::wire::{decode_frame, encode_frame};

const LISTENER_TOKEN: Token = Token(0);
const WAKE_TOKEN: Token = Token(1);
const FIRST_SESSION_TOKEN: usize = 2;
const DEFAULT_READ_BUFFER: usize = 16 * 1024;
const DEFAULT_MAX_FRAME: usize = 16 * 1024 * 1024;

/// 多连接事件驱动服务器的配置。
/// Configuration for the multi-connection event-driven server.
#[derive(Debug, Clone)]
pub struct HsmsEventedConfig {
    /// 最大同时连接数 / Maximum simultaneous connections.
    pub max_connections: usize,
    /// 每条连接初始读取缓冲区大小 / Initial read buffer capacity per connection.
    pub read_buffer_capacity: usize,
    /// 允许的最大 HSMS frame 大小 / Maximum accepted HSMS frame size.
    pub max_frame_size: usize,
    /// 应用事件有界队列大小 / Capacity of the bounded application event queue.
    pub event_capacity: usize,
    /// 控制命令有界队列大小 / Capacity of the bounded command queue.
    pub command_capacity: usize,
    /// 每条连接允许排队的最大出站字节数 / Maximum queued outbound bytes per connection.
    pub max_write_queue_bytes: usize,
    /// event loop shard 数量 / Number of event loop shards.
    pub worker_threads: usize,
    /// 应用事件队列满时的处理方式 / Behavior when the application event queue is full.
    pub event_overflow_policy: HsmsEventOverflowPolicy,
}

/// 应用事件队列满时的处理方式。
/// Behavior when the application event queue is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HsmsEventOverflowPolicy {
    /// 丢弃事件并保持连接 / Drop the event and keep the connection.
    Drop,
    /// 丢弃事件并关闭过载连接 / Drop the event and close the overloaded connection.
    Disconnect,
}

impl Default for HsmsEventedConfig {
    fn default() -> Self {
        Self {
            max_connections: 4096,
            read_buffer_capacity: DEFAULT_READ_BUFFER,
            max_frame_size: DEFAULT_MAX_FRAME,
            event_capacity: 65_536,
            command_capacity: 65_536,
            max_write_queue_bytes: 4 * 1024 * 1024,
            worker_threads: 1,
            event_overflow_policy: HsmsEventOverflowPolicy::Disconnect,
        }
    }
}

/// 多连接服务器中的连接标识。
/// Connection identifier inside the multi-connection server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HsmsConnectionId(u64);

impl HsmsConnectionId {
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

/// 事件驱动服务器发给应用层的事件。
/// Events delivered from the event-driven server to the application.
#[derive(Debug)]
pub enum HsmsEvent {
    Connected {
        connection_id: HsmsConnectionId,
    },
    Selected {
        connection_id: HsmsConnectionId,
    },
    Deselected {
        connection_id: HsmsConnectionId,
    },
    Data {
        connection_id: HsmsConnectionId,
        message: HsmsMessage,
        received_at: Instant,
    },
    Disconnected {
        connection_id: HsmsConnectionId,
    },
}

/// 多连接服务器的计数快照。
/// Counter snapshot for the multi-connection server.
#[derive(Debug, Clone, Copy, Default)]
pub struct HsmsEventedStats {
    pub accepted_connections: u64,
    pub active_connections: u64,
    pub selected_connections: u64,
    pub received_frames: u64,
    pub received_data: u64,
    pub dropped_events: u64,
    pub write_queue_overflows: u64,
    pub protocol_errors: u64,
    pub read_errors: u64,
    pub incomplete_frames: u64,
    pub overflow_disconnects: u64,
    pub register_errors: u64,
    pub reregister_errors: u64,
    pub write_errors: u64,
    pub protocol_closes: u64,
}

#[derive(Default)]
struct StatsInner {
    accepted_connections: AtomicU64,
    active_connections: AtomicU64,
    selected_connections: AtomicU64,
    received_frames: AtomicU64,
    received_data: AtomicU64,
    dropped_events: AtomicU64,
    write_queue_overflows: AtomicU64,
    protocol_errors: AtomicU64,
    read_errors: AtomicU64,
    incomplete_frames: AtomicU64,
    overflow_disconnects: AtomicU64,
    register_errors: AtomicU64,
    reregister_errors: AtomicU64,
    write_errors: AtomicU64,
    protocol_closes: AtomicU64,
}

impl StatsInner {
    fn snapshot(&self) -> HsmsEventedStats {
        HsmsEventedStats {
            accepted_connections: self.accepted_connections.load(Ordering::Relaxed),
            active_connections: self.active_connections.load(Ordering::Relaxed),
            selected_connections: self.selected_connections.load(Ordering::Relaxed),
            received_frames: self.received_frames.load(Ordering::Relaxed),
            received_data: self.received_data.load(Ordering::Relaxed),
            dropped_events: self.dropped_events.load(Ordering::Relaxed),
            write_queue_overflows: self.write_queue_overflows.load(Ordering::Relaxed),
            protocol_errors: self.protocol_errors.load(Ordering::Relaxed),
            read_errors: self.read_errors.load(Ordering::Relaxed),
            incomplete_frames: self.incomplete_frames.load(Ordering::Relaxed),
            overflow_disconnects: self.overflow_disconnects.load(Ordering::Relaxed),
            register_errors: self.register_errors.load(Ordering::Relaxed),
            reregister_errors: self.reregister_errors.load(Ordering::Relaxed),
            write_errors: self.write_errors.load(Ordering::Relaxed),
            protocol_closes: self.protocol_closes.load(Ordering::Relaxed),
        }
    }
}

enum ServerCommand {
    Shutdown,
}

enum ShardCommand {
    Add {
        connection_id: HsmsConnectionId,
        stream: TcpStream,
    },
    Send {
        connection_id: HsmsConnectionId,
        message: HsmsMessage,
    },
    Close {
        connection_id: HsmsConnectionId,
    },
    Shutdown,
}

#[derive(Clone)]
struct ShardRoute {
    command_tx: Sender<ShardCommand>,
    waker: Arc<Waker>,
}

struct ShardHandle {
    route: ShardRoute,
    join: Option<JoinHandle<()>>,
}

struct QueuedFrame {
    bytes: Vec<u8>,
    offset: usize,
}

struct EventedSession {
    id: HsmsConnectionId,
    stream: TcpStream,
    selected: bool,
    read_buffer: Vec<u8>,
    read_offset: usize,
    write_queue: VecDeque<QueuedFrame>,
    queued_write_bytes: usize,
}

/// 面向大量 HSMS-SS TCP 连接的事件驱动服务器。
/// Event-driven server for many HSMS-SS TCP connections.
pub struct HsmsEventedServer {
    local_addr: SocketAddr,
    command_tx: Sender<ServerCommand>,
    events: Receiver<HsmsEvent>,
    waker: Arc<Waker>,
    routes: Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    stats: Arc<StatsInner>,
    stopped: AtomicBool,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl HsmsEventedServer {
    /// 绑定地址并启动 event loop。
    /// Bind an address and start the event loop.
    pub fn bind(addr: SocketAddr, config: HsmsEventedConfig) -> Result<Self> {
        let domain = if addr.is_ipv4() {
            Domain::IPV4
        } else {
            Domain::IPV6
        };
        let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP)).map_err(Error::from)?;
        socket.set_reuse_address(true).map_err(Error::from)?;
        socket.bind(&addr.into()).map_err(Error::from)?;
        socket.listen(8192).map_err(Error::from)?;
        socket.set_nonblocking(true).map_err(Error::from)?;
        let mut listener = TcpListener::from_std(socket.into());
        let local_addr = listener.local_addr().map_err(Error::from)?;
        let poll = Poll::new().map_err(Error::from)?;
        poll.registry()
            .register(&mut listener, LISTENER_TOKEN, Interest::READABLE)
            .map_err(Error::from)?;
        let waker = Arc::new(Waker::new(poll.registry(), WAKE_TOKEN).map_err(Error::from)?);

        let event_capacity = config.event_capacity.max(1);
        let (command_tx, command_rx) = crossbeam_channel::bounded(1);
        let (event_tx, events) = crossbeam_channel::bounded(event_capacity);
        let (ready_tx, ready_rx) = crossbeam_channel::bounded(1);
        let stats = Arc::new(StatsInner::default());
        let routes = Arc::new(std::sync::RwLock::new(HashMap::new()));
        let stats_loop = Arc::clone(&stats);
        let routes_loop = Arc::clone(&routes);
        let join = thread::spawn(move || {
            run_event_loop(
                poll,
                listener,
                command_rx,
                event_tx,
                config,
                stats_loop,
                routes_loop,
                ready_tx,
            );
        });

        if ready_rx.recv().is_err() {
            let _ = join.join();
            return Err(Error::ChannelShutdown);
        }

        Ok(Self {
            local_addr,
            command_tx,
            events,
            waker,
            routes,
            stats,
            stopped: AtomicBool::new(false),
            join: Mutex::new(Some(join)),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn events(&self) -> Receiver<HsmsEvent> {
        self.events.clone()
    }

    pub fn try_event(&self) -> Option<HsmsEvent> {
        self.events.try_recv().ok()
    }

    pub fn recv_event(&self) -> Result<HsmsEvent> {
        self.events.recv().map_err(|_| Error::ChannelShutdown)
    }

    pub fn recv_event_timeout(&self, timeout: std::time::Duration) -> Result<Option<HsmsEvent>> {
        match self.events.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => Ok(None),
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => Err(Error::ChannelShutdown),
        }
    }

    /// 将报文加入指定连接的有界出站队列。
    /// Enqueue a message in the selected connection's bounded outbound queue.
    pub fn send(&self, connection_id: HsmsConnectionId, message: HsmsMessage) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(Error::ChannelShutdown);
        }
        let route = self
            .routes
            .read()
            .expect("evented routes")
            .get(&connection_id)
            .cloned()
            .ok_or(Error::Protocol("evented connection not found"))?;
        route
            .command_tx
            .try_send(ShardCommand::Send {
                connection_id,
                message,
            })
            .map_err(|error| match error {
                TrySendError::Full(_) => Error::Protocol("evented command queue full"),
                TrySendError::Disconnected(_) => Error::ChannelShutdown,
            })?;
        route.waker.wake().map_err(Error::from)
    }

    pub fn close_connection(&self, connection_id: HsmsConnectionId) -> Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let route = self
            .routes
            .read()
            .expect("evented routes")
            .get(&connection_id)
            .cloned()
            .ok_or(Error::Protocol("evented connection not found"))?;
        route
            .command_tx
            .try_send(ShardCommand::Close { connection_id })
            .map_err(|error| match error {
                TrySendError::Full(_) => Error::Protocol("evented command queue full"),
                TrySendError::Disconnected(_) => Error::ChannelShutdown,
            })?;
        route.waker.wake().map_err(Error::from)
    }

    pub fn stats(&self) -> HsmsEventedStats {
        self.stats.snapshot()
    }

    pub fn shutdown(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.command_tx.try_send(ServerCommand::Shutdown);
        let _ = self.waker.wake();
        if let Some(join) = self.join.lock().expect("evented server join").take() {
            let _ = join.join();
        }
    }
}

impl Drop for HsmsEventedServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_event_loop(
    mut poll: Poll,
    mut listener: TcpListener,
    command_rx: Receiver<ServerCommand>,
    event_tx: Sender<HsmsEvent>,
    config: HsmsEventedConfig,
    stats: Arc<StatsInner>,
    routes: Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    ready_tx: Sender<()>,
) {
    let worker_count = config.worker_threads.max(1);
    let mut shards = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let Ok(shard_poll) = Poll::new() else {
            return;
        };
        let Ok(shard_waker) = Waker::new(shard_poll.registry(), WAKE_TOKEN) else {
            return;
        };
        let shard_waker = Arc::new(shard_waker);
        let (shard_tx, shard_rx) = crossbeam_channel::bounded(config.command_capacity.max(1));
        let route = ShardRoute {
            command_tx: shard_tx,
            waker: Arc::clone(&shard_waker),
        };
        let event_tx_shard = event_tx.clone();
        let stats_shard = Arc::clone(&stats);
        let routes_shard = Arc::clone(&routes);
        let config_shard = config.clone();
        let join = thread::spawn(move || {
            run_shard_loop(
                shard_poll,
                shard_rx,
                event_tx_shard,
                config_shard,
                stats_shard,
                routes_shard,
            );
        });
        shards.push(ShardHandle {
            route,
            join: Some(join),
        });
    }

    let _ = ready_tx.send(());

    let mut events = Events::with_capacity(128);
    let mut next_shard = 0usize;
    let mut next_connection_id = 1u64;
    let mut stopping = false;

    while !stopping {
        if poll
            .poll(&mut events, Some(std::time::Duration::from_millis(100)))
            .is_err()
        {
            break;
        }
        for event in events.iter() {
            match event.token() {
                LISTENER_TOKEN => accept_connections(
                    &mut listener,
                    &mut shards,
                    &routes,
                    &mut next_shard,
                    &mut next_connection_id,
                    &stats,
                    &config,
                ),
                WAKE_TOKEN => stopping = drain_server_commands(&command_rx),
                _ => {}
            }
        }
        if !stopping {
            stopping = drain_server_commands(&command_rx);
        }
    }

    for shard in &shards {
        let _ = shard.route.command_tx.try_send(ShardCommand::Shutdown);
        let _ = shard.route.waker.wake();
    }
    for mut shard in shards {
        if let Some(join) = shard.join.take() {
            let _ = join.join();
        }
    }
    routes.write().expect("evented routes").clear();
}

fn accept_connections(
    listener: &mut TcpListener,
    shards: &mut [ShardHandle],
    routes: &Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    next_shard: &mut usize,
    next_connection_id: &mut u64,
    stats: &StatsInner,
    config: &HsmsEventedConfig,
) {
    loop {
        let (stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => break,
        };

        if routes.read().expect("evented routes").len() >= config.max_connections {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            continue;
        }

        let connection_id = HsmsConnectionId(*next_connection_id);
        *next_connection_id = next_connection_id.wrapping_add(1);
        if *next_connection_id == 0 {
            *next_connection_id = 1;
        }

        let shard_index = *next_shard % shards.len();
        *next_shard = next_shard.wrapping_add(1);
        let route = shards[shard_index].route.clone();
        routes
            .write()
            .expect("evented routes")
            .insert(connection_id, route.clone());

        let _ = stream.set_nodelay(true);
        if route
            .command_tx
            .try_send(ShardCommand::Add {
                connection_id,
                stream,
            })
            .is_err()
        {
            routes
                .write()
                .expect("evented routes")
                .remove(&connection_id);
            continue;
        }
        stats.accepted_connections.fetch_add(1, Ordering::Relaxed);
        let _ = route.waker.wake();
    }
}

fn drain_server_commands(command_rx: &Receiver<ServerCommand>) -> bool {
    loop {
        match command_rx.try_recv() {
            Ok(ServerCommand::Shutdown) => return true,
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => return false,
        }
    }
}

fn run_shard_loop(
    mut poll: Poll,
    command_rx: Receiver<ShardCommand>,
    event_tx: Sender<HsmsEvent>,
    config: HsmsEventedConfig,
    stats: Arc<StatsInner>,
    routes: Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
) {
    let mut events = Events::with_capacity(1024);
    let mut sessions = HashMap::<Token, EventedSession>::new();
    let mut id_to_token = HashMap::<HsmsConnectionId, Token>::new();
    let mut next_token = FIRST_SESSION_TOKEN;
    let mut stopping = false;

    while !stopping {
        if poll
            .poll(&mut events, Some(std::time::Duration::from_millis(100)))
            .is_err()
        {
            break;
        }

        for event in events.iter() {
            if event.token() == WAKE_TOKEN {
                stopping = drain_shard_commands(
                    &mut poll,
                    &mut sessions,
                    &mut id_to_token,
                    &command_rx,
                    &event_tx,
                    &stats,
                    &config,
                    &routes,
                    &mut next_token,
                );
                continue;
            }

            let token = event.token();
            let mut close = false;
            if let Some(session) = sessions.get_mut(&token) {
                if event.is_readable() {
                    close = match read_session(session, &event_tx, &stats, &config) {
                        Ok(close) => close,
                        Err(_) => {
                            stats.read_errors.fetch_add(1, Ordering::Relaxed);
                            true
                        }
                    };
                }
                if !close && event.is_writable() {
                    close = match write_session(session) {
                        Ok(close) => close,
                        Err(_) => {
                            stats.write_errors.fetch_add(1, Ordering::Relaxed);
                            true
                        }
                    };
                }
                if !close {
                    let interest = if session.write_queue.is_empty() {
                        Interest::READABLE
                    } else {
                        Interest::READABLE | Interest::WRITABLE
                    };
                    if poll
                        .registry()
                        .reregister(&mut session.stream, token, interest)
                        .is_err()
                    {
                        stats.reregister_errors.fetch_add(1, Ordering::Relaxed);
                        close = true;
                    }
                }
            }
            if close {
                remove_session(
                    &mut poll,
                    &mut sessions,
                    &mut id_to_token,
                    token,
                    &event_tx,
                    &stats,
                    &routes,
                    &config,
                );
            }
        }

        if !stopping {
            stopping = drain_shard_commands(
                &mut poll,
                &mut sessions,
                &mut id_to_token,
                &command_rx,
                &event_tx,
                &stats,
                &config,
                &routes,
                &mut next_token,
            );
        }
    }

    let tokens: Vec<Token> = sessions.keys().copied().collect();
    for token in tokens {
        remove_session(
            &mut poll,
            &mut sessions,
            &mut id_to_token,
            token,
            &event_tx,
            &stats,
            &routes,
            &config,
        );
    }
}

fn add_session(
    poll: &mut Poll,
    sessions: &mut HashMap<Token, EventedSession>,
    id_to_token: &mut HashMap<HsmsConnectionId, Token>,
    connection_id: HsmsConnectionId,
    mut stream: TcpStream,
    config: &HsmsEventedConfig,
    event_tx: &Sender<HsmsEvent>,
    stats: &StatsInner,
    routes: &Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    next_token: &mut usize,
) {
    let token = Token(*next_token);
    *next_token = next_token.wrapping_add(1);
    if *next_token < FIRST_SESSION_TOKEN {
        *next_token = FIRST_SESSION_TOKEN;
    }
    if poll
        .registry()
        .register(&mut stream, token, Interest::READABLE)
        .is_err()
    {
        stats.register_errors.fetch_add(1, Ordering::Relaxed);
        let _ = stream.shutdown(std::net::Shutdown::Both);
        routes
            .write()
            .expect("evented routes")
            .remove(&connection_id);
        return;
    }

    sessions.insert(
        token,
        EventedSession {
            id: connection_id,
            stream,
            selected: false,
            read_buffer: Vec::with_capacity(config.read_buffer_capacity.max(1024)),
            read_offset: 0,
            write_queue: VecDeque::new(),
            queued_write_bytes: 0,
        },
    );
    id_to_token.insert(connection_id, token);
    stats.active_connections.fetch_add(1, Ordering::Relaxed);
    if !emit_event(
        event_tx,
        HsmsEvent::Connected { connection_id },
        stats,
        config.event_overflow_policy,
    ) {
        remove_session(
            poll,
            sessions,
            id_to_token,
            token,
            event_tx,
            stats,
            routes,
            config,
        );
    }
}

fn drain_shard_commands(
    poll: &mut Poll,
    sessions: &mut HashMap<Token, EventedSession>,
    id_to_token: &mut HashMap<HsmsConnectionId, Token>,
    command_rx: &Receiver<ShardCommand>,
    event_tx: &Sender<HsmsEvent>,
    stats: &StatsInner,
    config: &HsmsEventedConfig,
    routes: &Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    next_token: &mut usize,
) -> bool {
    loop {
        match command_rx.try_recv() {
            Ok(ShardCommand::Add {
                connection_id,
                stream,
            }) => add_session(
                poll,
                sessions,
                id_to_token,
                connection_id,
                stream,
                config,
                event_tx,
                stats,
                routes,
                next_token,
            ),
            Ok(ShardCommand::Send {
                connection_id,
                message,
            }) => {
                let Some(&token) = id_to_token.get(&connection_id) else {
                    continue;
                };
                let mut close = false;
                if let Some(session) = sessions.get_mut(&token) {
                    if queue_message(session, &message, config, stats).is_err() {
                        close = true;
                    } else if poll
                        .registry()
                        .reregister(
                            &mut session.stream,
                            token,
                            Interest::READABLE | Interest::WRITABLE,
                        )
                        .is_err()
                    {
                        stats.reregister_errors.fetch_add(1, Ordering::Relaxed);
                        close = true;
                    }
                }
                if close {
                    remove_session(
                        poll,
                        sessions,
                        id_to_token,
                        token,
                        event_tx,
                        stats,
                        routes,
                        config,
                    );
                }
            }
            Ok(ShardCommand::Close { connection_id }) => {
                if let Some(token) = id_to_token.get(&connection_id).copied() {
                    remove_session(
                        poll,
                        sessions,
                        id_to_token,
                        token,
                        event_tx,
                        stats,
                        routes,
                        config,
                    );
                }
            }
            Ok(ShardCommand::Shutdown) => return true,
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => return false,
        }
    }
}
fn read_session(
    session: &mut EventedSession,
    event_tx: &Sender<HsmsEvent>,
    stats: &StatsInner,
    config: &HsmsEventedConfig,
) -> Result<bool> {
    let mut buffer = [0u8; 16 * 1024];
    let mut peer_closed = false;
    loop {
        match session.stream.read(&mut buffer) {
            Ok(0) => {
                peer_closed = true;
                break;
            }
            Ok(n) => session.read_buffer.extend_from_slice(&buffer[..n]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Error::from(error)),
        }
    }

    loop {
        let available = session
            .read_buffer
            .len()
            .saturating_sub(session.read_offset);
        if available < 4 {
            break;
        }
        let start = session.read_offset;
        let msg_len = u32::from_be_bytes([
            session.read_buffer[start],
            session.read_buffer[start + 1],
            session.read_buffer[start + 2],
            session.read_buffer[start + 3],
        ]) as usize;
        if msg_len < 10 || msg_len > config.max_frame_size {
            stats.protocol_errors.fetch_add(1, Ordering::Relaxed);
            return Ok(true);
        }
        let total = 4 + msg_len;
        if available < total {
            break;
        }
        let message = {
            let frame = &session.read_buffer[start..start + total];
            decode_frame(frame)
                .map_err(|error| {
                    stats.protocol_errors.fetch_add(1, Ordering::Relaxed);
                    error
                })?
                .0
        };
        session.read_offset += total;
        stats.received_frames.fetch_add(1, Ordering::Relaxed);
        if handle_message(session, message, event_tx, stats, config)? {
            return Ok(true);
        }
    }

    compact_read_buffer(session);
    if peer_closed
        && session
            .read_buffer
            .len()
            .saturating_sub(session.read_offset)
            > 0
    {
        stats.incomplete_frames.fetch_add(1, Ordering::Relaxed);
    }
    Ok(peer_closed)
}

fn handle_message(
    session: &mut EventedSession,
    message: HsmsMessage,
    event_tx: &Sender<HsmsEvent>,
    stats: &StatsInner,
    config: &HsmsEventedConfig,
) -> Result<bool> {
    match message.message_type() {
        HsmsMessageType::SelectReq => {
            let status = if session.selected {
                SelectStatus::Actived
            } else {
                session.selected = true;
                stats.selected_connections.fetch_add(1, Ordering::Relaxed);
                if !emit_event(
                    event_tx,
                    HsmsEvent::Selected {
                        connection_id: session.id,
                    },
                    stats,
                    config.event_overflow_policy,
                ) {
                    return Ok(true);
                }
                SelectStatus::Success
            };
            let response = build_select_response(&message, status)?;
            queue_message(session, &response, config, stats)?;
        }
        HsmsMessageType::DeselectReq => {
            let status = if session.selected {
                session.selected = false;
                stats.selected_connections.fetch_sub(1, Ordering::Relaxed);
                if !emit_event(
                    event_tx,
                    HsmsEvent::Deselected {
                        connection_id: session.id,
                    },
                    stats,
                    config.event_overflow_policy,
                ) {
                    return Ok(true);
                }
                DeselectStatus::Success
            } else {
                DeselectStatus::NoSelected
            };
            let response = build_deselect_response(&message, status)?;
            queue_message(session, &response, config, stats)?;
        }
        HsmsMessageType::LinktestReq => {
            let response = build_linktest_response(&message)?;
            queue_message(session, &response, config, stats)?;
        }
        HsmsMessageType::SeparateReq => {
            stats.protocol_closes.fetch_add(1, Ordering::Relaxed);
            return Ok(true);
        }
        HsmsMessageType::Data => {
            if !session.selected {
                let response = build_reject_request(&message, RejectReason::NotSelected)?;
                queue_message(session, &response, config, stats)?;
            } else {
                stats.received_data.fetch_add(1, Ordering::Relaxed);
                if !emit_event(
                    event_tx,
                    HsmsEvent::Data {
                        connection_id: session.id,
                        message,
                        received_at: Instant::now(),
                    },
                    stats,
                    config.event_overflow_policy,
                ) {
                    return Ok(true);
                }
            }
        }
        HsmsMessageType::SelectRsp
        | HsmsMessageType::DeselectRsp
        | HsmsMessageType::LinktestRsp
        | HsmsMessageType::RejectReq => {
            if session.selected {
                if !emit_event(
                    event_tx,
                    HsmsEvent::Data {
                        connection_id: session.id,
                        message,
                        received_at: Instant::now(),
                    },
                    stats,
                    config.event_overflow_policy,
                ) {
                    return Ok(true);
                }
            }
        }
        HsmsMessageType::Undefined => {
            stats.protocol_closes.fetch_add(1, Ordering::Relaxed);
            return Ok(true);
        }
    }
    Ok(false)
}

fn queue_message(
    session: &mut EventedSession,
    message: &HsmsMessage,
    config: &HsmsEventedConfig,
    stats: &StatsInner,
) -> Result<()> {
    let bytes = encode_frame(message)?;
    let next_size = session.queued_write_bytes.saturating_add(bytes.len());
    if next_size > config.max_write_queue_bytes {
        stats.write_queue_overflows.fetch_add(1, Ordering::Relaxed);
        return Err(Error::Protocol("evented write queue full"));
    }
    session.queued_write_bytes = next_size;
    session
        .write_queue
        .push_back(QueuedFrame { bytes, offset: 0 });
    Ok(())
}

fn write_session(session: &mut EventedSession) -> Result<bool> {
    while let Some(frame) = session.write_queue.front_mut() {
        match session.stream.write(&frame.bytes[frame.offset..]) {
            Ok(0) => return Ok(true),
            Ok(n) => {
                frame.offset += n;
                session.queued_write_bytes = session.queued_write_bytes.saturating_sub(n);
                if frame.offset == frame.bytes.len() {
                    session.write_queue.pop_front();
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Error::from(error)),
        }
    }
    Ok(false)
}

fn compact_read_buffer(session: &mut EventedSession) {
    if session.read_offset == 0 {
        return;
    }
    if session.read_offset == session.read_buffer.len() {
        session.read_buffer.clear();
        session.read_offset = 0;
    } else if session.read_offset >= 64 * 1024
        || session.read_offset * 2 >= session.read_buffer.len()
    {
        session.read_buffer.copy_within(session.read_offset.., 0);
        let new_len = session.read_buffer.len() - session.read_offset;
        session.read_buffer.truncate(new_len);
        session.read_offset = 0;
    }
}

fn emit_event(
    event_tx: &Sender<HsmsEvent>,
    event: HsmsEvent,
    stats: &StatsInner,
    policy: HsmsEventOverflowPolicy,
) -> bool {
    match event_tx.try_send(event) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => {
            stats.dropped_events.fetch_add(1, Ordering::Relaxed);
            if matches!(policy, HsmsEventOverflowPolicy::Disconnect) {
                stats.overflow_disconnects.fetch_add(1, Ordering::Relaxed);
            }
            matches!(policy, HsmsEventOverflowPolicy::Drop)
        }
        Err(TrySendError::Disconnected(_)) => false,
    }
}

fn remove_session(
    poll: &mut Poll,
    sessions: &mut HashMap<Token, EventedSession>,
    id_to_token: &mut HashMap<HsmsConnectionId, Token>,
    token: Token,
    event_tx: &Sender<HsmsEvent>,
    stats: &StatsInner,
    routes: &Arc<std::sync::RwLock<HashMap<HsmsConnectionId, ShardRoute>>>,
    config: &HsmsEventedConfig,
) {
    let Some(mut session) = sessions.remove(&token) else {
        return;
    };
    let _ = poll.registry().deregister(&mut session.stream);
    id_to_token.remove(&session.id);
    routes.write().expect("evented routes").remove(&session.id);
    if session.selected {
        stats.selected_connections.fetch_sub(1, Ordering::Relaxed);
    }
    stats.active_connections.fetch_sub(1, Ordering::Relaxed);
    let _ = session.stream.shutdown(std::net::Shutdown::Both);
    emit_event(
        event_tx,
        HsmsEvent::Disconnected {
            connection_id: session.id,
        },
        stats,
        config.event_overflow_policy,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsms::{build_select_request, read_frame, write_frame};
    use crate::secs2::Secs2;
    use std::net::TcpStream as StdTcpStream;
    use std::time::Duration;

    fn next_event(server: &HsmsEventedServer) -> HsmsEvent {
        server
            .recv_event_timeout(Duration::from_secs(2))
            .unwrap()
            .expect("event")
    }

    #[test]
    fn evented_server_accepts_select_and_data() {
        let server =
            HsmsEventedServer::bind("127.0.0.1:0".parse().unwrap(), HsmsEventedConfig::default())
                .unwrap();
        let mut client = StdTcpStream::connect(server.local_addr()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let connection_id = loop {
            if let HsmsEvent::Connected { connection_id } = next_event(&server) {
                break connection_id;
            }
        };

        let select = build_select_request([0, 0, 0, 1]).unwrap();
        write_frame(&mut client, &select).unwrap();
        let selected_id = loop {
            match next_event(&server) {
                HsmsEvent::Selected { connection_id } => break connection_id,
                HsmsEvent::Connected { .. } => {}
                _ => {}
            }
        };
        assert_eq!(selected_id, connection_id);
        let select_rsp = read_frame(&mut client).unwrap();
        assert_eq!(select_rsp.message_type(), HsmsMessageType::SelectRsp);

        let body = Secs2::ascii("EVENT").unwrap();
        let message =
            crate::hsms::build_data_message(10, 6, 11, false, body, [0, 0, 0, 2]).unwrap();
        write_frame(&mut client, &message).unwrap();
        match next_event(&server) {
            HsmsEvent::Data {
                connection_id,
                message,
                ..
            } => {
                assert_eq!(connection_id, selected_id);
                assert_eq!(message.get_stream(), 6);
                assert_eq!(message.secs2().get_ascii().unwrap(), "EVENT");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        server.shutdown();
    }

    #[test]
    fn evented_server_disconnects_on_event_queue_overflow() {
        let mut config = HsmsEventedConfig::default();
        config.event_capacity = 1;
        config.event_overflow_policy = HsmsEventOverflowPolicy::Disconnect;
        let server = HsmsEventedServer::bind("127.0.0.1:0".parse().unwrap(), config).unwrap();
        let mut client = StdTcpStream::connect(server.local_addr()).unwrap();
        let select = build_select_request([0, 0, 0, 3]).unwrap();
        write_frame(&mut client, &select).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let stats = server.stats();
            if stats.dropped_events > 0 && stats.active_connections == 0 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "event queue overflow was not observed"
            );
            std::thread::yield_now();
        }

        server.shutdown();
    }
}
