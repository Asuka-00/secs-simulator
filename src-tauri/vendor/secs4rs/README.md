# secs4rs

面向半导体设备的 SEMI SECS/GEM 协议栈（Rust）。
SEMI SECS/GEM stack for semiconductor equipment, in Rust.

基于 [secs4java8](https://github.com/kenta-shimizu/secs4java8)（© Kenta Shimizu）。线字节、超时（T1–T8）、状态机与可区分错误与上游保持结果一致；内部用 Rust 惯用写法（`enum`、`Result`、组合），不是逐行翻译。
Based on secs4java8. Wire bytes, timeouts (T1–T8), state machines, and distinguishable errors match the upstream; internals are idiomatic Rust, not a line-by-line port.

`#![forbid(unsafe_code)]` 要求编译器拒绝 crate 中的 `unsafe` 代码。默认通信路径不依赖 Tokio 运行时。
`#![forbid(unsafe_code)]` makes the compiler reject `unsafe` code in the crate. The default communication path does not depend on the Tokio runtime.

## 能力 / Features

| 模块 / Module | 内容 / Contents |
|---|---|
| `secs2` | SECS-II 数据项 / items（`L` / `A` / `B` / `BOOLEAN` / `I*` / `U*` / `F*` / JIS8 / UNICODE） |
| `hsms` / `hsms_ss` / `hsms_gs` | HSMS 线帧、Select/Linktest、SS / GS 通信器 / frames and communicators |
| `hsms::HsmsEventedServer` | 面向大量 HSMS-SS 连接的 mio 事件驱动 backend、有界事件队列和多 shard I/O / mio event-driven backend, bounded event queue, and sharded I/O for high connection counts |
| `secs1` / `secs1_on_tcp_ip` | SECS-I 分块、ENQ/EOT/ACK、TCP 客户端与 Receiver / blocks and TCP |
| `gem` | Clock、ACK、S1 / S2 / S5 / S6 / S7 / S9 / S10 / S13 |
| `sml` | SML 解析 / parser |
| `property` | 通信器使用的 get/set/wait 反应式属性 / reactive properties |

## 安装 / Install

```toml
[dependencies]
secs4rs = "0.1"
```

## 示例 / Example

```rust
use secs4rs::secs2::Secs2;

fn main() -> Result<(), secs4rs::secs2::Error> {
    let body = Secs2::list([
        Secs2::ascii("MDLN")?,
        Secs2::ascii("1.0.0")?,
    ])?;

    assert_eq!(body.get_ascii_at(&[0])?, "MDLN");
    let _wire = body.get_bytes_list(244);
    Ok(())
}
```

HSMS-SS（阻塞 TCP + 线程 / blocking TCP + threads）：

```rust
use secs4rs::hsms::HsmsConnectionMode;
use secs4rs::hsms_ss::{HsmsSsCommunicator, HsmsSsCommunicatorConfig};
use std::net::SocketAddr;
use std::sync::Arc;

let cfg = HsmsSsCommunicatorConfig::new();
cfg.set_session_id(10).unwrap();
cfg.set_connection_mode(HsmsConnectionMode::Active);
cfg.set_socket_address("127.0.0.1:5000".parse::<SocketAddr>().unwrap());
cfg.timeout().set_t3(45.0);

let comm = Arc::new(HsmsSsCommunicator::new_instance(cfg));
comm.open_active().expect("open");
// send_data / poll_data_message / close …
```

## 构建与测试 / Build and test

```bash
cargo test
cargo build --release
```

## 性能 / Performance

运行 release 性能示例：

```bash
cargo run -p secs4rs --release --example performance
```

以下结果来自 Apple M1 Max、10 核 CPU、64 GB 内存的 macOS 环境。测试使用约 8 KiB 的复合 HSMS 报文，包含 ASCII、U4、F8、Binary 和嵌套 List。结果是本机一次 release 测量，实际数值会随 CPU 负载、操作系统调度和网络栈状态变化。

| 项目 / Benchmark | 结果 / Result |
|---|---:|
| `encode_frame` | 420 ns/op |
| `decode_frame` | 1.14 µs/op |
| `HsmsMessage::clone` | 10.17 ns/op |
| `Secs2::to_bytes` | 426 ns/op |
| TCP loopback roundtrip | 3.24 µs/op |

编码、解码和 `Secs2` 序列化结果包含协议头和数据体处理。TCP loopback 项目还包含本机 TCP socket 和线程调度开销。性能示例使用 20,000 次迭代测量编解码和 clone，使用 10,000 次迭代测量 TCP loopback。

The benchmark is intended for regression tracking. It measures a composite HSMS message of approximately 8 KiB in a release build and includes ASCII, U4, F8, Binary, and nested List values.

### 多连接压力 / Multi-connection load

`HsmsEventedServer` 使用一个 accept loop 和可配置数量的 event loop shard。每条连接由一个 shard 管理，连接状态包含可复用读取缓冲区和有界写队列。SELECT、DESELECT、LINKTEST 会在 backend 内部完成控制应答，已选择连接收到的 DATA 会作为 `HsmsEvent::Data` 交给应用层。

`HsmsEventedConfig::default()` 使用 1 个 shard。Apple M1 Max 上的 1000 连接测试中，1 个 shard 已经提供稳定吞吐。更高 shard 数量适合在连接建立速率可控时使用。

```bash
cargo build -p secs4rs --release --example multi_connection_performance

SECS4RS_BENCH_MODE=evented \
SECS4RS_EVENTED_WORKERS=1 \
SECS4RS_CONNECTIONS=1000 \
SECS4RS_MESSAGES_PER_CONNECTION=100 \
SECS4RS_PAYLOAD_BYTES=256 \
/Users/kairo/.cargo/target/release/examples/multi_connection_performance
```

压力示例还支持以下环境变量。

| 变量 / Variable | 默认值 / Default | 用途 / Purpose |
|---|---:|---|
| `SECS4RS_BENCH_MODE` | `evented` | `evented` 或 `blocking` |
| `SECS4RS_EVENTED_WORKERS` | `1` | event loop shard 数量 |
| `SECS4RS_CONNECTIONS` | `1000` | 客户端连接数 |
| `SECS4RS_MESSAGES_PER_CONNECTION` | `100` | 每条连接发送的 DATA 数量 |
| `SECS4RS_PAYLOAD_BYTES` | `256` | 每条 DATA 的 Binary payload 字节数 |
| `SECS4RS_CLIENT_CONNECT_DELAY_US` | `0` | 客户端建立连接之间的延迟，适合验证更大连接突发规模 |

压力测试在 Apple M1 Max、10 核 CPU、64 GB 内存、macOS 环境中使用 release 构建完成。1000 连接结果取 3 次完成运行的中位数。

| 模式 / Mode | 连接数 / Connections | 消息数 / Messages | 吞吐 / Throughput | p99 应用队列等待 | 峰值 RSS | backend 线程 |
|---|---:|---:|---:|---:|---:|---:|
| evented，1 shard | 1000 | 100000 | 258,628 msg/s | 81.54 µs | 42.2 MiB | 2 |
| blocking baseline | 1000 | 100000 | 264,201 msg/s | 143.17 µs | 35.9 MiB | 1000 |
| evented，1 shard，长压测 | 1000 | 500000 | 263,983 msg/s | 307.58 µs | 69.1 MiB | 2 |
| evented，4 shard，1 ms 建连间隔 | 2000 | 200000 | 246,463 msg/s | 2.77 ms | 83.3 MiB | 5 |

`p99 应用队列等待` 从 backend 生成事件的时间开始计算，到 benchmark 主线程取得事件结束。它反映应用事件队列和调度等待，未包含完整 TCP 端到端延迟。`blocking baseline` 是压力示例内的一连接一线程 worker，用于资源模型对照，未直接调用库中的 `HsmsSessionIo`。

2000 连接命令使用 `SECS4RS_CLIENT_CONNECT_DELAY_US=1000`，让连接建立速率低于 macOS 的 `kern.ipc.somaxconn=128`。该延迟只发生在建连阶段，未计入 DATA 吞吐计时。1000 连接默认命令无需设置该变量。

```bash
SECS4RS_CLIENT_CONNECT_DELAY_US=1000 \
SECS4RS_BENCH_MODE=evented \
SECS4RS_EVENTED_WORKERS=4 \
SECS4RS_CONNECTIONS=2000 \
SECS4RS_MESSAGES_PER_CONNECTION=100 \
SECS4RS_PAYLOAD_BYTES=256 \
/Users/kairo/.cargo/target/release/examples/multi_connection_performance
```

应用事件队列默认使用 `HsmsEventOverflowPolicy::Disconnect`。队列满时会增加 `dropped_events` 和 `overflow_disconnects`，然后关闭过载连接。需要保持连接并自行处理丢弃行为时，可以设置 `HsmsEventOverflowPolicy::Drop`。

当前事件驱动 backend 是低层 HSMS 事件 API。现有 `HsmsSsCommunicator` 仍然使用阻塞 socket 和连接线程模型。`HsmsEventedServer` 已覆盖多连接接入、SELECT/DESELECT/LINKTEST 控制报文、DATA 接收、基础出站队列和统计，应用层需要自行完成 W-bit 事务匹配、T3/T6/T7/T8 业务策略以及 GEM 事件分发。

## 设计要点 / Design notes

- **结果一致**是契约：同一 wire、同一超时、同一错误种类。
  **Result parity** is the contract: same wire, timeouts, and error kinds.
- BOOLEAN `TRUE` = `0xFF`；空 SECS-II 项 `size()` = `-1`。
- 超时：float 秒 → 毫秒（`T3(45.0)` → `45000` ms）。
  Timeouts: float seconds → milliseconds.
- `HsmsSsCommunicator` 默认使用阻塞 `TcpStream` + 线程。高连接数场景可使用 `HsmsEventedServer`，通信核心不依赖 Tokio。
  `HsmsSsCommunicator` uses blocking `TcpStream` + threads by default. `HsmsEventedServer` serves high connection counts without a Tokio runtime.

## 许可 / License

[Apache License 2.0](./LICENSE)，与上游 [secs4java8](https://github.com/kenta-shimizu/secs4java8) 一致。
