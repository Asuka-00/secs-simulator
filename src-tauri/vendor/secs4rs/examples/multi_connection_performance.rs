use std::env;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use mio::net::TcpStream as MioTcpStream;
use mio::{Events, Interest, Poll, Token};
use secs4rs::hsms::{
    build_data_message, build_select_request, build_select_response, decode_frame, encode_frame,
    read_frame, write_frame, HsmsEvent, HsmsEventedConfig, HsmsEventedServer, HsmsEventedStats,
    HsmsMessageType,
};
use secs4rs::secs2::Secs2;

const DEFAULT_CONNECTIONS: usize = 1_000;
const DEFAULT_MESSAGES_PER_CONNECTION: usize = 100;
const DEFAULT_PAYLOAD_BYTES: usize = 256;
const BENCH_THREAD_STACK_BYTES: usize = 256 * 1024;

struct BenchmarkResult {
    mode: &'static str,
    connections: usize,
    messages: usize,
    elapsed: Duration,
    p99_queue_latency: Duration,
    server_threads: usize,
    evented_stats: Option<HsmsEventedStats>,
}

impl BenchmarkResult {
    fn print(&self) {
        let throughput = self.messages as f64 / self.elapsed.as_secs_f64();
        println!("mode={}", self.mode);
        println!("connections={}", self.connections);
        println!("messages={}", self.messages);
        println!("elapsed_ms={:.2}", self.elapsed.as_secs_f64() * 1_000.0);
        println!("throughput_messages_per_sec={:.2}", throughput);
        println!(
            "p99_queue_latency_us={:.2}",
            self.p99_queue_latency.as_secs_f64() * 1_000_000.0
        );
        println!("server_threads={}", self.server_threads);
        if let Some(stats) = self.evented_stats {
            println!("accepted_connections={}", stats.accepted_connections);
            println!("active_connections={}", stats.active_connections);
            println!("selected_connections={}", stats.selected_connections);
            println!("received_frames={}", stats.received_frames);
            println!("received_data={}", stats.received_data);
            println!("dropped_events={}", stats.dropped_events);
            println!("protocol_errors={}", stats.protocol_errors);
            println!("read_errors={}", stats.read_errors);
            println!("incomplete_frames={}", stats.incomplete_frames);
            println!("overflow_disconnects={}", stats.overflow_disconnects);
            println!("register_errors={}", stats.register_errors);
            println!("reregister_errors={}", stats.reregister_errors);
            println!("write_errors={}", stats.write_errors);
            println!("protocol_closes={}", stats.protocol_closes);
        }
    }
}

fn main() {
    let mode = env::var("SECS4RS_BENCH_MODE").unwrap_or_else(|_| "evented".to_owned());
    let connections = env_usize("SECS4RS_CONNECTIONS", DEFAULT_CONNECTIONS);
    let messages_per_connection = env_usize(
        "SECS4RS_MESSAGES_PER_CONNECTION",
        DEFAULT_MESSAGES_PER_CONNECTION,
    );
    let payload_bytes = env_usize("SECS4RS_PAYLOAD_BYTES", DEFAULT_PAYLOAD_BYTES);

    let result = match mode.as_str() {
        "evented" => run_evented(connections, messages_per_connection, payload_bytes),
        "blocking" => run_blocking(connections, messages_per_connection, payload_bytes),
        other => panic!("SECS4RS_BENCH_MODE must be evented or blocking, got {other}"),
    };
    result.print();
}

fn run_evented(
    connections: usize,
    messages_per_connection: usize,
    payload_bytes: usize,
) -> BenchmarkResult {
    let mut config = HsmsEventedConfig::default();
    let evented_workers = env_usize("SECS4RS_EVENTED_WORKERS", 1).max(1);
    config.max_connections = connections + 16;
    config.worker_threads = evented_workers;
    config.event_capacity = (connections * messages_per_connection)
        .saturating_add(connections * 2)
        .max(1);
    config.command_capacity = connections.saturating_mul(2).max(1);
    let server = HsmsEventedServer::bind("127.0.0.1:0".parse().unwrap(), config).unwrap();
    let wire = Arc::new(build_data_wire(payload_bytes));
    let total_messages = connections * messages_per_connection;
    let barrier = Arc::new(Barrier::new(2));
    let finish_barrier = Arc::new(Barrier::new(2));
    let client_failed = Arc::new(AtomicBool::new(false));
    let client = spawn_client_driver(
        server.local_addr(),
        connections,
        messages_per_connection,
        Arc::clone(&wire),
        Arc::clone(&barrier),
        Arc::clone(&finish_barrier),
        Arc::clone(&client_failed),
    );

    let mut selected = 0usize;
    while selected < connections {
        if client_failed.load(Ordering::Acquire) {
            panic!("client driver failed during SELECT: {:?}", server.stats());
        }
        match server.recv_event_timeout(Duration::from_secs(30)).unwrap() {
            Some(HsmsEvent::Selected { .. }) => selected += 1,
            Some(_) => {}
            None => panic!("timed out waiting for evented connections to select"),
        }
    }

    let start = Instant::now();
    barrier.wait();
    let mut latencies = Vec::with_capacity(total_messages);
    let mut received = 0usize;
    while received < total_messages {
        if client_failed.load(Ordering::Acquire) {
            panic!("client driver failed during DATA: {:?}", server.stats());
        }
        match server.recv_event_timeout(Duration::from_secs(30)).unwrap() {
            Some(HsmsEvent::Data { received_at, .. }) => {
                latencies.push(Instant::now().saturating_duration_since(received_at));
                received += 1;
            }
            Some(_) => {}
            None => panic!(
                "timed out waiting for evented DATA frames: {:?}",
                server.stats()
            ),
        }
    }
    let elapsed = start.elapsed();
    finish_barrier.wait();
    client.join().unwrap();
    server.shutdown();
    let evented_stats = Some(server.stats());

    BenchmarkResult {
        mode: "evented",
        connections,
        messages: total_messages,
        elapsed,
        p99_queue_latency: percentile_99(&mut latencies),
        server_threads: evented_workers + 1,
        evented_stats,
    }
}

fn run_blocking(
    connections: usize,
    messages_per_connection: usize,
    payload_bytes: usize,
) -> BenchmarkResult {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let wire = Arc::new(build_data_wire(payload_bytes));
    let total_messages = connections * messages_per_connection;
    let barrier = Arc::new(Barrier::new(2));
    let finish_barrier = Arc::new(Barrier::new(2));
    let client_failed = Arc::new(AtomicBool::new(false));
    let selected = Arc::new(AtomicUsize::new(0));
    let (latency_tx, latency_rx) = crossbeam_channel::unbounded();
    let client = spawn_client_driver(
        address,
        connections,
        messages_per_connection,
        Arc::clone(&wire),
        Arc::clone(&barrier),
        Arc::clone(&finish_barrier),
        Arc::clone(&client_failed),
    );

    let mut accepted_streams = Vec::with_capacity(connections);
    for _ in 0..connections {
        let (stream, _) = listener.accept().unwrap();
        accepted_streams.push(stream);
    }

    let mut workers = Vec::with_capacity(connections);
    for stream in accepted_streams {
        let selected_for_worker = Arc::clone(&selected);
        let latency_tx_for_worker = latency_tx.clone();
        workers.push(spawn_bench_thread(move || {
            blocking_connection_worker(
                stream,
                messages_per_connection,
                selected_for_worker,
                latency_tx_for_worker,
            );
        }));
    }
    drop(latency_tx);

    while selected.load(Ordering::Acquire) < connections {
        if client_failed.load(Ordering::Acquire) {
            panic!("client driver failed during blocking SELECT");
        }
        thread::yield_now();
    }

    let start = Instant::now();
    barrier.wait();
    let mut latencies = Vec::with_capacity(total_messages);
    for _ in 0..total_messages {
        let received_at = latency_rx.recv().unwrap();
        latencies.push(Instant::now().saturating_duration_since(received_at));
    }
    let elapsed = start.elapsed();
    finish_barrier.wait();

    for worker in workers {
        worker.join().unwrap();
    }
    client.join().unwrap();

    BenchmarkResult {
        mode: "blocking",
        connections,
        messages: total_messages,
        elapsed,
        p99_queue_latency: percentile_99(&mut latencies),
        server_threads: connections,
        evented_stats: None,
    }
}

fn blocking_connection_worker(
    mut stream: TcpStream,
    messages_per_connection: usize,
    selected: Arc<AtomicUsize>,
    latency_tx: Sender<Instant>,
) {
    let select = read_frame(&mut stream).unwrap();
    assert_eq!(select.message_type(), HsmsMessageType::SelectReq);
    let response = build_select_response(&select, secs4rs::hsms::SelectStatus::Success).unwrap();
    write_frame(&mut stream, &response).unwrap();
    selected.fetch_add(1, Ordering::Release);

    for _ in 0..messages_per_connection {
        let message = read_frame(&mut stream).unwrap();
        assert_eq!(message.message_type(), HsmsMessageType::Data);
        latency_tx.send(Instant::now()).unwrap();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BenchClientPhase {
    Connecting,
    WaitingSelect,
    Selected,
    Sending,
    Finished,
}

struct BenchClient {
    stream: MioTcpStream,
    select_wire: Vec<u8>,
    select_offset: usize,
    read_buffer: Vec<u8>,
    read_offset: usize,
    data_wire: Arc<Vec<u8>>,
    messages_per_connection: usize,
    messages_sent: usize,
    frame_offset: usize,
    phase: BenchClientPhase,
}

fn spawn_client_driver(
    address: SocketAddr,
    connections: usize,
    messages_per_connection: usize,
    wire: Arc<Vec<u8>>,
    barrier: Arc<Barrier>,
    finish_barrier: Arc<Barrier>,
    client_failed: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    let connect_delay = Duration::from_micros(
        env_usize("SECS4RS_CLIENT_CONNECT_DELAY_US", 0)
            .try_into()
            .expect("client connect delay fits in u64"),
    );
    spawn_bench_thread(move || {
        run_client_driver(
            address,
            connections,
            messages_per_connection,
            wire,
            barrier,
            finish_barrier,
            client_failed,
            connect_delay,
        );
    })
}

fn spawn_bench_thread<F>(job: F) -> thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    thread::Builder::new()
        .stack_size(BENCH_THREAD_STACK_BYTES)
        .spawn(job)
        .expect("spawn benchmark thread")
}

fn connect_client(address: SocketAddr) -> MioTcpStream {
    loop {
        match MioTcpStream::connect(address) {
            Ok(stream) => return stream,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::AddrNotAvailable
                        | ErrorKind::ConnectionRefused
                        | ErrorKind::WouldBlock
                ) =>
            {
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("client connect failed: {error}"),
        }
    }
}

fn run_client_driver(
    address: SocketAddr,
    connections: usize,
    messages_per_connection: usize,
    wire: Arc<Vec<u8>>,
    barrier: Arc<Barrier>,
    finish_barrier: Arc<Barrier>,
    client_failed: Arc<AtomicBool>,
    connect_delay: Duration,
) {
    let mut poll = Poll::new().expect("create client poll");
    let mut events = Events::with_capacity(connections.max(1024));
    let mut clients = Vec::with_capacity(connections);

    for index in 0..connections {
        let mut stream = connect_client(address);
        stream.set_nodelay(true).expect("set client nodelay");
        let token = Token(index + 1);
        poll.registry()
            .register(&mut stream, token, Interest::READABLE | Interest::WRITABLE)
            .expect("register client stream");
        let select = build_select_request((index as u32 + 1).to_be_bytes()).unwrap();
        let select_wire = encode_frame(&select).unwrap();
        clients.push(BenchClient {
            stream,
            select_wire,
            select_offset: 0,
            read_buffer: Vec::with_capacity(16 * 1024),
            read_offset: 0,
            data_wire: Arc::clone(&wire),
            messages_per_connection,
            messages_sent: 0,
            frame_offset: 0,
            phase: BenchClientPhase::Connecting,
        });
        if !connect_delay.is_zero() {
            thread::sleep(connect_delay);
        }
    }

    let mut selected = 0usize;
    while selected < connections {
        poll.poll(&mut events, Some(Duration::from_secs(30)))
            .expect("poll client select");
        if events.is_empty() {
            panic!("timed out waiting for client SELECT responses");
        }
        for event in events.iter() {
            let index = event.token().0 - 1;
            let client = &mut clients[index];
            if event.is_writable()
                && matches!(
                    client.phase,
                    BenchClientPhase::Connecting | BenchClientPhase::WaitingSelect
                )
            {
                let selected_wire_written = flush_select(client);
                if selected_wire_written {
                    client.phase = BenchClientPhase::WaitingSelect;
                    poll.registry()
                        .reregister(&mut client.stream, event.token(), Interest::READABLE)
                        .expect("reregister client for select response");
                }
            }
            if event.is_readable() && client.phase == BenchClientPhase::WaitingSelect {
                match read_select_response(client) {
                    Ok(true) => {
                        client.phase = BenchClientPhase::Selected;
                        selected += 1;
                        poll.registry()
                            .reregister(&mut client.stream, event.token(), Interest::READABLE)
                            .expect("reregister selected client");
                    }
                    Ok(false) => {}
                    Err(error) => {
                        client_failed.store(true, Ordering::Release);
                        eprintln!("client SELECT failed: {error}");
                        return;
                    }
                }
            }
        }
    }

    barrier.wait();

    for (index, client) in clients.iter_mut().enumerate() {
        client.phase = BenchClientPhase::Sending;
        let finished = flush_data(client);
        if finished {
            client.phase = BenchClientPhase::Finished;
        } else {
            poll.registry()
                .reregister(&mut client.stream, Token(index + 1), Interest::WRITABLE)
                .expect("reregister sending client");
        }
    }

    let mut finished = clients
        .iter()
        .filter(|client| client.phase == BenchClientPhase::Finished)
        .count();
    while finished < connections {
        poll.poll(&mut events, Some(Duration::from_secs(30)))
            .expect("poll client data");
        if events.is_empty() {
            panic!("timed out writing client DATA frames");
        }
        for event in events.iter() {
            let index = event.token().0 - 1;
            let client = &mut clients[index];
            if event.is_writable() && client.phase == BenchClientPhase::Sending {
                if flush_data(client) {
                    client.phase = BenchClientPhase::Finished;
                    finished += 1;
                    poll.registry()
                        .reregister(&mut client.stream, event.token(), Interest::READABLE)
                        .expect("reregister finished client");
                }
            }
        }
    }

    finish_barrier.wait();
}

fn flush_select(client: &mut BenchClient) -> bool {
    while client.select_offset < client.select_wire.len() {
        match client
            .stream
            .write(&client.select_wire[client.select_offset..])
        {
            Ok(0) => panic!("client SELECT socket closed while writing"),
            Ok(bytes) => client.select_offset += bytes,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return false,
            Err(error) if error.kind() == ErrorKind::NotConnected => return false,
            Err(error) => panic!("client SELECT write failed: {error}"),
        }
    }
    true
}

fn read_select_response(client: &mut BenchClient) -> Result<bool, String> {
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match client.stream.read(&mut buffer) {
            Ok(0) => return Err("client SELECT socket closed before response".to_owned()),
            Ok(bytes) => client.read_buffer.extend_from_slice(&buffer[..bytes]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => break,
            Err(error) => return Err(format!("client SELECT read failed: {error}")),
        }
    }

    let available = client.read_buffer.len().saturating_sub(client.read_offset);
    if available < 4 {
        return Ok(false);
    }
    let start = client.read_offset;
    let message_length = u32::from_be_bytes([
        client.read_buffer[start],
        client.read_buffer[start + 1],
        client.read_buffer[start + 2],
        client.read_buffer[start + 3],
    ]) as usize;
    let total = 4 + message_length;
    if available < total {
        return Ok(false);
    }
    let (message, _) = decode_frame(&client.read_buffer[start..start + total])
        .map_err(|error| format!("client SELECT decode failed: {error}"))?;
    if message.message_type() != HsmsMessageType::SelectRsp {
        return Err(format!(
            "client expected SELECT.rsp, got {:?}",
            message.message_type()
        ));
    }
    client.read_offset += total;
    compact_client_buffer(client);
    Ok(true)
}

fn flush_data(client: &mut BenchClient) -> bool {
    while client.messages_sent < client.messages_per_connection {
        match client
            .stream
            .write(&client.data_wire[client.frame_offset..])
        {
            Ok(0) => panic!("client DATA socket closed while writing"),
            Ok(bytes) => client.frame_offset += bytes,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return false,
            Err(error) => panic!("client DATA write failed: {error}"),
        }
        if client.frame_offset == client.data_wire.len() {
            client.frame_offset = 0;
            client.messages_sent += 1;
        }
    }
    true
}

fn compact_client_buffer(client: &mut BenchClient) {
    if client.read_offset == client.read_buffer.len() {
        client.read_buffer.clear();
        client.read_offset = 0;
    }
}

fn build_data_wire(payload_bytes: usize) -> Vec<u8> {
    let payload: Vec<u8> = (0..payload_bytes).map(|index| index as u8).collect();
    let message = build_data_message(
        10,
        6,
        11,
        false,
        Secs2::binary(payload).unwrap(),
        [0, 0, 0, 2],
    )
    .unwrap();
    encode_frame(&message).unwrap()
}

fn percentile_99(values: &mut [Duration]) -> Duration {
    if values.is_empty() {
        return Duration::ZERO;
    }
    values.sort_unstable();
    let index = ((values.len() - 1) * 99) / 100;
    values[index]
}

fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}
