# chitin-esp-node

ESP32 node firmware with TCP+yamux multiplexing, 16-byte frame protocol, and ping/pong heartbeat.

![ESP-IDF](https://img.shields.io/badge/ESP--IDF-v5.1+-blue)
![Rust](https://img.shields.io/badge/Rust-xtensa--esp32-orange)

---

## Overview

**chitin-esp-node** is ESP32 firmware built with ESP-IDF that connects to a concentrator over TCP, multiplexes the connection using the [yamux](https://github.com/hashicorp/yamux/blob/master/spec.md) protocol, exchanges fixed 16-byte frames, and implements a ping/pong heartbeat mechanism.

The node acts as a yamux **client** -- it initiates the TCP connection and opens streams to the concentrator (yamux server). This is one component in the larger chitin system.

**Language split:**

- **C++** -- application layer (WiFi init, task orchestration, ping/pong logic)
- **Rust** -- core protocol (yamux session, frame codec), exposed via C FFI
- **C** -- TCP transport (ESP-IDF lwIP BSD sockets)

---

## Architecture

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

---

## Frame Format

All frames are fixed-size (16 bytes) with no length prefix.

```
Offset  Size  Field
──────  ────  ─────
0       1     version   (0x01)
1       1     msg_type  (0x01=ping, 0x02=pong, 0x03=data, ...)
2       2     stream_id (big-endian u16, maps to yamux stream)
4       4     sequence  (big-endian u32, monotonic counter)
8       4     payload   (application-defined, 4 bytes)
12      4     checksum  (CRC-32 over bytes 0..11)
```

The checksum is a CRC-32 computed over the first 12 bytes of the frame (bytes 0 through 11 inclusive).

---

## Directory Structure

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
├── tools/                          # Test concentrator and utilities
│   └── concentrator.py             # Minimal TCP yamux server for testing
│
└── README.md                       # This file
```

---

## Prerequisites

### Hardware

- ESP32 dev board (ESP32-WROOM-32 or similar)
- USB cable and serial driver for flashing

### ESP-IDF

- **ESP-IDF v5.1+** installed and sourced
- `$IDF_PATH` environment variable set
- Run `. $IDF_PATH/export.sh` to activate the ESP-IDF environment

### Rust Toolchain

- [`rustup`](https://rustup.rs/) installed
- ESP32 Rust target support via one of:
  - `xtensa-esp32-none-elf` target (for `no_std` builds)
  - [`espup`](https://github.com/esp-rs/espup) for full ESP32 Rust toolchain setup
- [`cbindgen`](https://github.com/mozilla/cbindgen) installed:
  ```bash
  cargo install cbindgen
  ```

### Network

- A 2.4GHz WiFi network the ESP32 can join (STA mode)
- A machine on the same network to run the test concentrator

---

## Getting Started

1. **Clone the repository with submodules:**
   ```bash
   git clone --recursive https://github.com/tmzt/chitin-esp-node.git
   cd chitin-esp-node
   ```
   *Or, if you already cloned it:*
   ```bash
   git submodule update --init --recursive
   ```

2. **Configuration:**

### `main/node_config.h`

The configuration is managed via `main/node_config.h`. This file is not tracked by git to prevent accidental disclosure of credentials.

1. **Copy the sample configuration:**
   ```bash
   cp main/node_config.sample.h main/node_config.h
   ```

2. **Edit `main/node_config.h`** with your WiFi credentials and concentrator details:

| Setting | Description | Default |
|---------|-------------|---------|
| `WIFI_SSID` | WiFi network name | `"your_ssid"` |
| `WIFI_PASSWORD` | WiFi password | `"your_password"` |
| `CONCENTRATOR_IP` | Concentrator IPv4 address | `"192.168.1.100"` |
| `CONCENTRATOR_PORT` | Concentrator TCP port | `5555` |
| `PING_INTERVAL_S` | Seconds between pings | `10` |
| `PONG_TIMEOUT_S` | Seconds to wait for pong before reconnect | `5` |

### `sdkconfig.defaults`

ESP-IDF Kconfig defaults for WiFi mode, lwIP settings, flash size, partition table, and log levels. These are applied on first build.

### Interactive Configuration

You can also use `idf.py menuconfig` to adjust ESP-IDF settings interactively.

---

## Building

1. **Clone the repository:**
   ```bash
   git clone <repo-url>
   cd chitin-esp-node
   ```

2. **Source the ESP-IDF environment:**
   ```bash
   . $IDF_PATH/export.sh
   ```

3. **Set the target to ESP32:**
   ```bash
   idf.py set-target esp32
   ```

4. **Build the project:**
   ```bash
   idf.py build
   ```

The build system invokes `cargo build` automatically for the Rust component via the CMake integration in `components/chitin_core/CMakeLists.txt`. You do not need to build the Rust code separately.

---

## Flashing and Monitoring

**Flash the firmware:**
```bash
idf.py -p /dev/ttyUSB0 flash
```

**Monitor serial output:**
```bash
idf.py -p /dev/ttyUSB0 monitor
```

**Flash and monitor in one step:**
```bash
idf.py -p /dev/ttyUSB0 flash monitor
```

> Replace `/dev/ttyUSB0` with your device's serial port (e.g., `/dev/tty.usbserial-*` on macOS, `COM3` on Windows).

### Expected Serial Output

On successful boot, you should see log messages similar to:

```
I (xxx) wifi: connected to AP, channel N
I (xxx) wifi: got IP: 192.168.1.42
I (xxx) tcp: connected to concentrator 192.168.1.100:5555
I (xxx) yamux: session established
I (xxx) ping: sent ping seq=1
I (xxx) pong: received pong seq=1 rtt=12ms
I (xxx) ping: sent ping seq=2
I (xxx) pong: received pong seq=2 rtt=11ms
```

---

## Testing

### Rust Unit Tests (Host)

Run the Rust test suite on your development machine (no ESP32 needed):

```bash
cd components/chitin_core
cargo test
```

Tests cover:

- Frame encode/decode round-trip (`decode(encode(frame)) == frame`)
- Checksum validation (corrupted frames are rejected with `ChecksumMismatch`)
- Boundary values (`stream_id = 0, 0xFFFF`; `sequence = 0, 0xFFFFFFFF`)
- Yamux stream open/close
- Yamux backpressure handling

### Integration Tests (On-Device)

Integration tests require the ESP32 connected to a network with the test concentrator running.

1. Start the test concentrator (see [Test Concentrator](#test-concentrator) below)
2. Flash and monitor the node: `idf.py -p /dev/ttyUSB0 flash monitor`
3. Verify in the serial log:
   - At least 5 consecutive ping/pong cycles with matching sequence numbers
   - Ping-to-pong latency < 500ms on a local network
   - After killing and restarting the concentrator, the node reconnects within 30s and resumes ping/pong

### Build Verification

| Check | Criteria |
|-------|----------|
| `idf.py build` | Compiles with zero warnings (`-Werror` for C++, `#![deny(warnings)]` for Rust) |
| `cargo test` (host) | All Rust unit tests pass |
| Flash size | Firmware fits in default 4MB flash with OTA partition |
| RAM usage | Free heap after WiFi + yamux init > 100KB |

---

## Test Concentrator

A minimal test concentrator lives in the `tools/` directory. It is a TCP server that speaks yamux and is used to validate the node firmware during development.

### Running

```bash
cd tools/
python concentrator.py
```

### What It Does

- Listens on a configurable TCP port
- Accepts yamux connections (as server)
- On receiving a ping frame: validates the checksum, swaps `msg_type` to pong (`0x02`), and sends the frame back
- Optionally sends frames with bad CRC to test the node's rejection logic

### Bad-CRC Testing

To test that the node correctly rejects corrupted frames:

```bash
python concentrator.py --bad-crc
```

The node should log a CRC mismatch warning and discard the frame without crashing.

---

## Protocol Details

### Yamux

This project uses the [yamux protocol](https://github.com/hashicorp/yamux/blob/master/spec.md) for stream multiplexing over a single TCP connection. The ESP32 node is always the yamux **client** (dialer); the concentrator is the yamux **server**.

### Ping/Pong Flow

1. **Node opens a yamux stream** (dedicated control stream)
2. **Every N seconds** (configurable via `PING_INTERVAL_S`, default 10s), the node sends a **ping frame**:
   - `msg_type = 0x01`
   - `sequence` = monotonically incrementing counter
   - CRC-32 checksum computed over bytes 0..11
3. **Concentrator responds** with a **pong frame**:
   - `msg_type = 0x02`
   - Same `sequence` number as the ping
4. **Node logs the round-trip time** (time between sending ping and receiving the matching pong)
5. **Timeout handling**: if no pong is received within `PONG_TIMEOUT_S` seconds, the node tears down the connection and triggers a reconnect with exponential backoff

---

## Troubleshooting

### WiFi Not Connecting

- Verify `WIFI_SSID` and `WIFI_PASSWORD` in `main/node_config.h`
- Ensure the network is **2.4GHz** (ESP32 does not support 5GHz)
- Check that the AP is within range

### TCP Connection Refused

- Verify `CONCENTRATOR_IP` and `CONCENTRATOR_PORT` in `main/node_config.h`
- Ensure the concentrator is running and listening on the expected port
- Check firewall rules on the concentrator host

### Build Fails on Rust Component

- Ensure the ESP32 Rust target is installed (`rustup target list | grep xtensa` or verify via `espup`)
- Ensure `$IDF_PATH` is set and the ESP-IDF environment is sourced
- Ensure `cbindgen` is installed: `cargo install cbindgen`

### CRC Mismatch Warnings

- **Expected** if using the test concentrator with `--bad-crc` flag
- **Unexpected** in normal operation -- indicates transport corruption or a bug in the frame codec

### Node Not Reconnecting

- Check that `PONG_TIMEOUT_S` is set to a reasonable value (default 5s)
- Monitor serial logs for reconnection attempts and backoff timers
- Ensure the concentrator is reachable after restart

---

## License

TBD
