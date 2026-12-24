use std::hint::black_box;
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

use secs4rs::hsms::{
    build_data_message, decode_frame, encode_frame, read_frame, write_frame, HsmsMessage,
};
use secs4rs::secs2::Secs2;

fn build_message() -> HsmsMessage {
    let body = Secs2::list([
        Secs2::ascii("PERFORMANCE-TEST").unwrap(),
        Secs2::uint4((0..128u32).collect::<Vec<_>>()).unwrap(),
        Secs2::float8((0..64).map(|v| v as f64 * 0.25).collect::<Vec<_>>()).unwrap(),
        Secs2::binary((0..4096).map(|v| v as u8).collect::<Vec<_>>()).unwrap(),
        Secs2::list((0..32).map(|v| Secs2::uint8([v as u64, v as u64 + 1]).unwrap())).unwrap(),
    ])
    .unwrap();
    build_data_message(10, 6, 11, true, body, [0, 0, 0, 1]).unwrap()
}

fn report(name: &str, iterations: u64, elapsed_ns: u128, bytes: usize) {
    let ns_per_op = elapsed_ns as f64 / iterations as f64;
    let mb_per_second = if bytes == 0 {
        0.0
    } else {
        (bytes as f64 * iterations as f64) / (elapsed_ns as f64 / 1_000_000_000.0) / 1_048_576.0
    };
    println!("{name:20} {ns_per_op:12.2} ns/op {mb_per_second:12.2} MiB/s");
}

fn main() {
    let message = build_message();
    let wire = encode_frame(&message).unwrap();
    let iterations = 20_000u64;

    for _ in 0..1_000 {
        black_box(encode_frame(&message).unwrap());
        black_box(decode_frame(&wire).unwrap());
        black_box(message.clone());
    }

    let start = Instant::now();
    for _ in 0..iterations {
        black_box(encode_frame(&message).unwrap());
    }
    report(
        "encode_frame",
        iterations,
        start.elapsed().as_nanos(),
        wire.len(),
    );

    let start = Instant::now();
    for _ in 0..iterations {
        black_box(decode_frame(&wire).unwrap());
    }
    report(
        "decode_frame",
        iterations,
        start.elapsed().as_nanos(),
        wire.len(),
    );

    let start = Instant::now();
    for _ in 0..iterations {
        black_box(message.clone());
    }
    report(
        "message_clone",
        iterations,
        start.elapsed().as_nanos(),
        wire.len(),
    );

    let start = Instant::now();
    for _ in 0..iterations {
        black_box(message.secs2().to_bytes());
    }
    report(
        "secs2_to_bytes",
        iterations,
        start.elapsed().as_nanos(),
        wire.len() - 14,
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let transport_message = build_data_message(
        10,
        6,
        11,
        false,
        Secs2::ascii("PING").unwrap(),
        [0, 0, 0, 2],
    )
    .unwrap();
    let transport_iterations = 10_000u64;
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for _ in 0..transport_iterations {
            black_box(read_frame(&mut stream).unwrap());
        }
    });
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_nodelay(true).unwrap();
    let start = Instant::now();
    for _ in 0..transport_iterations {
        write_frame(&mut stream, &transport_message).unwrap();
    }
    let elapsed = start.elapsed().as_nanos();
    server.join().unwrap();
    report(
        "tcp_roundtrip",
        transport_iterations,
        elapsed,
        transport_message.to_wire().unwrap().len(),
    );
}
