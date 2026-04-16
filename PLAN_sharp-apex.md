# Implementation Plan: chitin-esp-node (sharp-apex)

## 1. Project Overview

Build an ESP32 firmware node using ESP-IDF that:

- Connects to a concentrator over TCP
- Multiplexes the TCP connection using the yamux protocol
- Exchanges 16-byte frames over yamux streams
- Implements a ping/pong heartbeat mechanism
- Uses C++ for the application layer and Rust for the yamux/framing core

The node acts as a yamux **client** — it initiates the TCP connection and opens streams to the concentrator (yamux server).

---

## 2. Architecture

```
┌─────────────────────────────────────────────────┐
│  ESP32 Node                                     │
│                                                 │
│  ┌───────────┐    ┌───────────┐                 │
│  │ App Layer │───>│  Yamux    │                  │
│  │  (C++)    │    │  Session  │                  │
│  │           │    │  (Rust)   │                  │
│  │ ping/pong │    ├───────────┤                  │
│  │ handler   │    │  Frame    │                  │
│  │           │    │  Codec    │                  │
│  │           │    │  (Rust)   │                  │
│  └───────────┘    └─────┬─────┘                  │
│                         │                        │
│                   ┌─────┴─────┐                  │
│                   │  TCP/IP   │                  │
│                   │  (lwIP)   │                  │
│                   └─────┬─────┘                  │
│                         │ WiFi                   │
└─────────────────────────┼───────────────────────┘
                          │
                    ┌─────┴─────┐
                    │Concentrator│
                    └───────────┘
```

### Layer Responsibilities

| Layer | Language | Role |
|-------|----------|------|
| **App (main)** | C++ | WiFi init, task orchestration, ping/pong logic |
| **Yamux session** | Rust | Stream multiplexing over a single TCP socket |
| **Frame codec** | Rust | Encode/decode 16-byte frames, exposed via C FFI |
| **TCP transport** | C (ESP-IDF lwIP) | BSD socket connect/read/write |

### 16-Byte Frame Format

```
Offset  Size  Field
──────  ────  ─────
0       1     version   (0x01)
1       1     msg_type  (0x01=ping, 0x02=pong, 0x03=data, …)
2       2     stream_id (big-endian u16, maps to yamux stream)
4       4     sequence  (big-endian u32, monotonic counter)
8       4     payload   (application-defined, 4 bytes)
12      4     checksum  (CRC-32 over bytes 0..11)
```

Total: 16 bytes, fixed-size, no length prefix needed.

---

## 3. File / Directory Structure

```
chitin-esp-node/
├── CMakeLists.txt                  # Top-level ESP-IDF project CMake
├── sdkconfig.defaults              # Default Kconfig values (WiFi, lwIP, etc.)
├── partitions.csv                  # Partition table (optional, default is fine)
│
├── main/
│   ├── CMakeLists.txt              # Component registration for main
│   ├── main.cpp                    # app_main(): WiFi, TCP connect, task spawn
│   ├── wifi_station.h / .cpp       # WiFi STA init helpers
│   ├── tcp_transport.h / .cpp      # TCP socket connect/read/write wrappers
│   ├── ping_pong.h / .cpp          # Ping/pong task: send pings, handle pongs
│   └── node_config.h               # Compile-time config (IP, port, intervals)
│
├── components/
│   └── chitin_core/                # Rust component (yamux + frame codec)
│       ├── CMakeLists.txt          # Builds Rust lib, links into ESP-IDF
│       ├── Cargo.toml              # Rust crate config
│       ├── cbindgen.toml           # Generate C header from Rust
│       ├── include/
│       │   └── chitin_core.h       # Auto-generated C FFI header
│       └── src/
│           ├── lib.rs              # Crate root, re-exports
│           ├── ffi.rs              # #[no_mangle] extern "C" functions
│           ├── frame.rs            # Frame struct, encode/decode, CRC-32
│           ├── yamux_session.rs    # Yamux session wrapper
│           └── yamux_stream.rs     # Per-stream read/write abstraction
│
├── SPEC_sharp-apex.md
├── PLAN_sharp-apex.md              # This file
└── README.md                       # (not created unless requested)
```

---

## 4. Dependencies

### ESP-IDF (C/C++ side)

- **ESP-IDF v5.x** (v5.1+ recommended for stable Rust interop)
- Built-in components used: `esp_wifi`, `esp_event`, `nvs_flash`, `lwip`, `esp_netif`, `freertos`
- No third-party C/C++ libraries required

### Rust side (Cargo.toml)

| Crate | Purpose |
|-------|---------|
| `yamux` (0.13+) | Yamux protocol implementation |
| `crc32fast` | CRC-32 checksum for frame validation |
| `heapless` (optional) | No-alloc buffers if needed |
| `log` | Logging (bridge to ESP-IDF `esp_log`) |

### Rust–ESP32 Toolchain

- `esp-idf-sys` or the `esp-rs` ecosystem (`esp-hal`, `esp-idf-svc`) — only if needed beyond raw FFI
- Alternatively, build as a pure `no_std` static library using the `xtensa-esp32-none-elf` target (simpler integration)
- **Recommended approach**: Build Rust as a `staticlib` (`cdylib` is not applicable for bare-metal) with `#![no_std]` and link it into the ESP-IDF build via CMake `ExternalProject` or a custom component CMakeLists.txt

### Build Tools

- `idf.py` (ESP-IDF build system)
- `cargo` with appropriate ESP32 Rust target
- `cbindgen` for generating C headers from Rust

---

## 5. Step-by-Step Implementation

### Phase 1: Project Scaffold & Build System

1. **Create top-level `CMakeLists.txt`** — standard ESP-IDF project boilerplate (`cmake_minimum_required`, `include($ENV{IDF_PATH}/tools/cmake/project.cmake)`, `project(chitin_esp_node)`).
2. **Create `main/CMakeLists.txt`** — register main component with `idf_component_register(SRCS ... INCLUDE_DIRS ... REQUIRES ...)`.
3. **Create `sdkconfig.defaults`** — set WiFi mode to STA, enable lwIP socket API, set flash size, partition table, log level.
4. **Create `components/chitin_core/` scaffold** — `Cargo.toml` (lib crate, `crate-type = ["staticlib"]`), `cbindgen.toml`, `CMakeLists.txt` that invokes `cargo build` and links the resulting `.a`.
5. **Verify**: `idf.py build` succeeds with an empty `app_main()` and a Rust lib that exports a single trivial FFI function.

### Phase 2: WiFi & TCP Transport (C++)

6. **Implement `wifi_station.cpp`** — initialize NVS, `esp_netif`, `esp_event_loop`, configure WiFi STA with SSID/password from `node_config.h`, connect, wait for IP via event group bits.
7. **Implement `tcp_transport.cpp`** — `tcp_connect(ip, port)` returns a socket fd. `tcp_send(fd, buf, len)` and `tcp_recv(fd, buf, len)` wrappers with error handling and retry.
8. **Wire into `main.cpp`** — `app_main()` calls WiFi init, then TCP connect to the concentrator address.
9. **Verify**: Node boots, joins WiFi, TCP-connects to a test server (e.g., `nc -l 5555` on a dev machine), and logs success.

### Phase 3: Frame Codec (Rust)

10. **Implement `frame.rs`** — `Frame` struct with fields matching the 16-byte format. `Frame::encode(&self) -> [u8; 16]` and `Frame::decode(buf: &[u8; 16]) -> Result<Frame, FrameError>`. CRC-32 computed over bytes 0..12 using `crc32fast`.
11. **Implement `ffi.rs`** — `extern "C"` functions: `chitin_frame_encode(...)`, `chitin_frame_decode(...)`, operating on raw byte buffers.
12. **Generate `chitin_core.h`** via `cbindgen`.
13. **Verify**: Write Rust unit tests (`cargo test` on host) that round-trip frames and reject corrupted checksums.

### Phase 4: Yamux Session (Rust)

14. **Implement `yamux_session.rs`** — wrap the `yamux` crate's `Connection` type. Provide FFI-friendly init/poll/read/write functions. The Rust side needs I/O callbacks that the C++ side satisfies (pass TCP fd's read/write through function pointers or a trait object behind FFI).
15. **Implement `yamux_stream.rs`** — thin wrapper for opening a stream, writing a frame into it, reading a frame from it.
16. **Expose via `ffi.rs`** — `chitin_yamux_new(read_cb, write_cb) -> *mut Session`, `chitin_yamux_open_stream(session) -> stream_id`, `chitin_yamux_send(session, stream_id, frame_buf, len)`, `chitin_yamux_recv(session, stream_id, frame_buf, len)`, `chitin_yamux_poll(session)`.
17. **Verify**: Host-side integration test — two yamux endpoints in a Rust test, send/receive frames over an in-memory transport.

### Phase 5: Ping/Pong Protocol (C++)

18. **Implement `ping_pong.cpp`** — FreeRTOS task that:
    - Opens a yamux stream (stream 0 or a dedicated control stream).
    - Every N seconds (configurable in `node_config.h`, default 10s), constructs a ping frame (`msg_type=0x01`, incrementing sequence), encodes via `chitin_frame_encode`, sends via `chitin_yamux_send`.
    - Listens for pong frames (`msg_type=0x02`) on the same stream. Validates checksum and matching sequence.
    - Logs round-trip time. If no pong received within timeout, logs a warning / triggers reconnect.
19. **Wire into `main.cpp`** — after TCP connect, create yamux session, spawn ping/pong task.
20. **Verify**: Run against a test concentrator (a simple Python/Rust script that echoes pings as pongs). Confirm ping/pong exchange in serial logs.

### Phase 6: Reconnection & Robustness

21. **TCP reconnect logic** — if socket errors or yamux session fails, tear down, wait with exponential backoff, reconnect.
22. **Watchdog** — enable ESP-IDF task watchdog on the ping/pong task; if it blocks too long, system resets.
23. **Verify**: Kill the test concentrator mid-session, confirm the node detects the failure and reconnects when the concentrator comes back.

---

## 6. Verification & Test Criteria

### Unit Tests (Rust, run on host)

| Test | Criteria |
|------|----------|
| Frame encode/decode round-trip | `decode(encode(frame)) == frame` for all msg_types |
| Frame checksum validation | Flipping any byte in an encoded frame causes `decode` to return `Err(ChecksumMismatch)` |
| Frame boundary values | `stream_id = 0, 0xFFFF`; `sequence = 0, 0xFFFFFFFF`; all msg_types |
| Yamux stream open/close | Open 3 streams, send a frame on each, receive correctly, close without error |
| Yamux backpressure | Sending faster than consumer reads does not panic or corrupt data |

### Integration Tests (on-device or QEMU)

| Test | Criteria |
|------|----------|
| WiFi connect | Node obtains IP within 10s of boot, logged via `ESP_LOGI` |
| TCP connect | Node connects to concentrator IP:port, logged |
| Yamux handshake | Yamux session established (no protocol errors in logs) |
| Ping/pong exchange | At least 5 consecutive ping/pong cycles complete with matching sequence numbers |
| Round-trip timing | Ping-to-pong latency logged and < 500ms on local network |
| Reconnect on disconnect | After concentrator drops, node reconnects within 30s and resumes ping/pong |
| Checksum rejection | Concentrator sends a frame with bad CRC; node logs warning and discards it |
| Long-running stability | Node runs for 1 hour with continuous ping/pong, no memory leaks (free heap stable ±5%) |

### Build Verification

| Check | Criteria |
|-------|----------|
| `idf.py build` | Compiles with zero warnings (`-Werror` for C++, `#![deny(warnings)]` for Rust) |
| `cargo test` (host) | All Rust unit tests pass |
| Flash size | Firmware fits in default 4MB flash with OTA partition |
| RAM usage | Free heap after WiFi+yamux init > 100KB |

### Test Concentrator (helper tool, not part of firmware)

A minimal test concentrator script (Python or Rust) is needed to validate the node. It should:
- Listen on a TCP port
- Accept yamux connections (as server)
- On receiving a ping frame: validate checksum, swap msg_type to pong, send back
- Optionally: send frames with bad CRC to test rejection
- This can live in a `tools/` directory and is not flashed to the ESP32

---

## 7. Open Questions / Decisions to Confirm

1. **Rust `std` vs `no_std`**: Using `no_std` + `staticlib` is simpler for ESP-IDF linking but limits available yamux crate options. The `yamux` crate from libp2p requires `std`. Alternatives: port a minimal yamux implementation in `no_std`, or use `esp-idf-sys` to get a `std`-like environment on ESP32.
2. **WiFi credentials**: Hardcoded in `node_config.h` for now, or use `menuconfig` / NVS provisioning?
3. **Concentrator address**: Hardcoded IP:port, mDNS discovery, or configurable via BLE provisioning?
4. **Yamux role**: This plan assumes the ESP32 is the yamux **client** (dialer). Confirm the concentrator is the yamux server.
5. **Frame `payload` field**: 4 bytes is enough for ping/pong (could carry a timestamp delta), but future message types may need more. Should the frame format support variable-length payloads, or is 16 bytes fixed for all message types?
