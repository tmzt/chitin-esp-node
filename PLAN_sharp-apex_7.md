# Implementation Plan: chitin-esp-node (sharp-apex v7)

## Focus of v7

**Create the Makefile** with build, flash, and monitor commands for the ESP32-S3-BOX-3. This is the immediate deliverable. All other sections are retained from v6 for context.

---

## 1. Project Overview

Build an ESP32-S3-BOX-3 firmware node using ESP-IDF that:

- Connects to a concentrator over TCP
- Multiplexes the TCP connection using the yamux protocol
- Exchanges 16-byte frames over yamux streams using the shared `network_transport::Frame` format
- Implements a ping/pong heartbeat mechanism
- Displays connection status, RTT, and diagnostics on the BOX-3's built-in LCD via LVGL
- **All application logic lives in Rust** — C++ is only used as a thin glue layer for ESP-IDF WiFi init and BSP/LVGL display setup

The node acts as a yamux **client** — it initiates the TCP connection and opens streams to the concentrator (yamux server).

**Architecture principle:** C++ is a ~100-line shim. `app_main()` initializes WiFi and the display, then hands control to Rust via a single FFI call. Rust drives the entire node lifecycle and calls back into C++ only for UI updates.

---

## 2. Architecture

```
+---------------------------------------------------------+
|  ESP32-S3-BOX-3 Node                                    |
|                                                         |
|  +------ Core 1 ------+  +------ Core 0 ------+        |
|  |    Rust (chitin_core)  |  |   C++ Glue        |       |
|  |                     |  |                    |        |
|  |  +-------------+   |  |  WiFi init         |        |
|  |  | ping/pong   |   |  |  BSP init          |        |
|  |  | handler     |   |  |  LVGL setup        |        |
|  |  +-------------+   |  |  UI update cbs     |        |
|  |  | yamux poller|   |  |                    |        |
|  |  | (thread)    |   |  +--------+-----------+        |
|  |  +-------------+   |           | SPI                 |
|  |  | Yamux Session   |  +--------+-----------+        |
|  |  +-------------+   |  |  ILI9341 LCD       |        |
|  |  | Frame Codec |   |  |  (320x240)         |        |
|  |  | (network_   |   |  +--------------------+        |
|  |  |  transport) |   |                                 |
|  |  +-------------+   |                                 |
|  |  | TCP (lwIP)  |   |                                 |
|  |  +------+------+   |                                 |
|  +---------+-----------+                                |
|            | WiFi (managed by C++ glue)                  |
+------------+--------------------------------------------+
             |
       +-----+-----+
       |Concentrator|
       +-----------+
```

### Layer Responsibilities

| Layer | Language | Role |
|-------|----------|------|
| **C++ Glue (`main/`)** | C++ | WiFi STA init, BSP display init, LVGL task, expose UI update callbacks to Rust via FFI |
| **Node Logic** | Rust | Ping/pong protocol, RTT tracking, reconnection, task orchestration |
| **Yamux session** | Rust | Stream multiplexing over a single TCP socket; connection poller thread |
| **Frame codec** | Rust (`network_transport`) | Encode/decode 16-byte frames — shared crate, not reimplemented |
| **TCP transport** | Rust (via `esp-idf-sys`) | BSD socket connect/read/write via lwIP |

### FFI Boundary

The FFI boundary is deliberately narrow. Data flows in **both directions**:

**C++ -> Rust (one call):**
- `chitin_node_run(config, callbacks)` — C++ calls this after WiFi is up; Rust takes over and never returns (runs the node main loop). The `callbacks` struct provides function pointers for UI updates.

**Rust -> C++ (callbacks):**
- `ui_set_wifi_status(status: *const c_char)`
- `ui_set_connection_status(status: *const c_char)`
- `ui_update_rtt(rtt_ms: u32)`
- `ui_log(line: *const c_char)`

Rust also calls lwIP socket functions directly via `esp-idf-sys` bindings.

### 16-Byte Frame Format (from `network_transport::Frame`)

This project uses the `network_transport` crate's `Frame` type directly. The wire format is:

```
Offset  Size  Field
------  ----  -----
0       1     version   (0x01)
1       1     msg_type  (0x01=ping, 0x02=pong, 0x03=data, ...)
2       2     stream_id (big-endian u16, maps to yamux stream)
4       4     sequence  (big-endian u32, monotonic counter)
8       4     payload   (application-defined, 4 bytes)
12      4     checksum  (CRC-32 over bytes 0..11)
```

Total: 16 bytes, fixed-size, no length prefix needed.

**We do NOT redefine this format.** The `network_transport` crate owns the `Frame` struct, its `encode()`/`decode()` methods, CRC-32 logic, and message type constants.

**Message types (defined by `network_transport`):**

| Value | Name | Direction | Payload semantics |
|-------|------|-----------|-------------------|
| `0x01` | Ping | node -> concentrator | Sender's timestamp (truncated ms, u32 big-endian) |
| `0x02` | Pong | concentrator -> node | Echo of ping's payload (same timestamp) |
| `0x03` | Data | bidirectional | Application-defined 4-byte value |

---

## 3. Target Hardware: ESP32-S3-BOX-3

| Feature | Detail |
|---------|--------|
| **SoC** | ESP32-S3 (dual-core Xtensa LX7, 240 MHz) |
| **Flash** | 16 MB Quad SPI |
| **PSRAM** | 8 MB Octal SPI |
| **Display** | 2.4" ILI9341 LCD, 320x240, SPI interface |
| **Touch** | TT21100 capacitive touch controller (I2C) |
| **Audio** | ES8311 codec + ES7210 ADC (not used in this project) |
| **WiFi** | 802.11 b/g/n |
| **USB** | USB-OTG for flashing and serial |

**Why BOX-3:** The built-in display provides real-time visibility into node status without requiring a serial monitor. Useful for deployment debugging and demos.

**BSP:** Use the official `esp-box-3` Board Support Package from the ESP-IDF component registry (`espressif/esp-box-3`), which handles pin configuration for the LCD, touch, and other peripherals.

---

## 4. File / Directory Structure

```
chitin-esp-node/
+-- Makefile                        # Developer-facing build commands (see Section 5)
+-- CMakeLists.txt                  # Top-level ESP-IDF project CMake
+-- sdkconfig.defaults              # Default Kconfig values (WiFi, lwIP, etc.)
+-- sdkconfig.defaults.esp32s3     # S3-specific overrides (PSRAM, flash, etc.)
+-- partitions.csv                  # Partition table (16MB flash layout)
|
+-- main/
|   +-- CMakeLists.txt              # Component registration for main
|   +-- main.cpp                    # app_main(): WiFi init, BSP init, call into Rust
|   +-- wifi_station.h / .cpp       # WiFi STA init helpers
|   +-- display_ui.h / .cpp         # LVGL UI: status screen, RTT, log tail
|   +-- node_config.h               # Compile-time config (SSID, password, IP, port)
|
+-- components/
|   +-- chitin_core/                # Rust component -- ALL node logic
|       +-- CMakeLists.txt          # Builds Rust lib, links into ESP-IDF
|       +-- Cargo.toml              # Depends on network_transport + yamux
|       +-- cbindgen.toml           # Generate C header from Rust
|       +-- include/
|       |   +-- chitin_core.h       # Auto-generated C FFI header
|       +-- src/
|           +-- lib.rs              # Crate root, re-exports
|           +-- ffi.rs              # #[no_mangle] extern "C" entry point + callback types
|           +-- node.rs             # Node main loop: connect, run yamux, ping/pong, reconnect
|           +-- ping_pong.rs        # Ping/pong protocol: send pings, match pongs, compute RTT
|           +-- tcp_transport.rs    # TCP socket wrappers (connect/read/write via lwIP)
|           +-- yamux_session.rs    # Yamux session wrapper + connection poller
|           +-- yamux_stream.rs     # Per-stream read/write abstraction
|
+-- tools/
    +-- test_concentrator/          # Test server for validating the node
        +-- Cargo.toml
        +-- src/
            +-- main.rs
```

---

## 5. Makefile: Build & Flash Commands (IMMEDIATE DELIVERABLE)

### Design Principles

1. **Thin wrapper over `idf.py`** — the Makefile does not duplicate build logic. Every target delegates to `idf.py` with the correct flags.
2. **Auto-source ESP-IDF environment** — if `IDF_PATH` is set but `idf.py` is not on `PATH`, the Makefile sources `export.sh` transparently. This avoids "idf.py not found" for developers who forgot to source the env.
3. **macOS-first serial port detection** — the default `PORT` glob tries `/dev/tty.usbmodem*` first (macOS), then falls back to Linux paths.
4. **No hidden state** — `make set-target` is explicit and only needed once after clone or `fullclean`.

### Prerequisites

The Makefile assumes:
- ESP-IDF v5.1+ is installed and `IDF_PATH` is set (or `$HOME/esp/esp-idf` exists)
- The ESP-IDF environment script (`export.sh`) has been sourced, OR the Makefile sources it automatically
- Rust `xtensa` toolchain is installed (`espup` or manual setup)
- `cbindgen` is installed (`cargo install cbindgen`)
- USB serial device is available at `PORT` (default: `/dev/tty.usbmodem*` on macOS, `/dev/ttyACM0` on Linux)

### Makefile Content

```makefile
# chitin-esp-node Makefile
# Wraps idf.py for ESP32-S3-BOX-3 firmware builds

# --- Configuration -----------------------------------------------------------
IDF_PATH     ?= $(HOME)/esp/esp-idf
PORT         ?= $(firstword $(wildcard /dev/tty.usbmodem* /dev/ttyACM0 /dev/ttyUSB0))
BAUD         ?= 460800
TARGET       := esp32s3
BUILD_DIR    := build
MONITOR_BAUD ?= 115200

# Source ESP-IDF environment if not already active
IDF_EXPORT := . $(IDF_PATH)/export.sh 2>/dev/null;

# --- Primary Targets ---------------------------------------------------------

.PHONY: all build flash monitor clean fullclean menuconfig size \
        set-target erase flash-monitor test-concentrator help

## Default: build the firmware image
all: build

## Set the chip target to ESP32-S3 (run once after clone or fullclean)
set-target:
	$(IDF_EXPORT) idf.py set-target $(TARGET)

## Build the firmware image (ELF + flashable binaries)
##   Triggers: CMake configure -> cbindgen -> cargo build -> C++ compile -> link -> bin
##   Outputs: build/chitin-esp-node.bin, build/bootloader/bootloader.bin,
##            build/partition_table/partition-table.bin
build:
	$(IDF_EXPORT) idf.py build

## Flash the firmware to the connected ESP32-S3-BOX-3
flash:
	$(IDF_EXPORT) idf.py -p $(PORT) -b $(BAUD) flash

## Open the serial monitor (Ctrl-] to exit)
monitor:
	$(IDF_EXPORT) idf.py -p $(PORT) -b $(MONITOR_BAUD) monitor

## Flash and immediately open the serial monitor
flash-monitor:
	$(IDF_EXPORT) idf.py -p $(PORT) -b $(BAUD) flash monitor

## Erase entire flash (use before first flash or to reset NVS)
erase:
	$(IDF_EXPORT) idf.py -p $(PORT) erase-flash

# --- Build Variants -----------------------------------------------------------

## Clean build artifacts (keeps sdkconfig)
clean:
	$(IDF_EXPORT) idf.py clean

## Full clean: remove build dir, sdkconfig, and managed_components
##   Requires re-running `make set-target` afterwards
fullclean:
	$(IDF_EXPORT) idf.py fullclean
	rm -rf managed_components

## Open interactive Kconfig menu (WiFi creds, log level, etc.)
menuconfig:
	$(IDF_EXPORT) idf.py menuconfig

## Print firmware size breakdown (text, data, bss per component)
size:
	$(IDF_EXPORT) idf.py size

## Print detailed size info per component
size-components:
	$(IDF_EXPORT) idf.py size-components

# --- Rust / cbindgen ----------------------------------------------------------

## Regenerate the C FFI header from Rust source
cbindgen:
	cd components/chitin_core && cbindgen --config cbindgen.toml --crate chitin_core --output include/chitin_core.h

## Run Rust unit tests on the host (not cross-compiled)
test-rust:
	cd components/chitin_core && cargo test

# --- Test Concentrator --------------------------------------------------------

## Build and run the test concentrator (desktop, listens on port 5555)
test-concentrator:
	cd tools/test_concentrator && cargo run -- --port 5555

## Run test concentrator with bad-CRC injection (every 5th pong)
test-concentrator-badcrc:
	cd tools/test_concentrator && cargo run -- --port 5555 --bad-crc-every 5

## Run test concentrator with artificial latency (6s, triggers timeout)
test-concentrator-latency:
	cd tools/test_concentrator && cargo run -- --port 5555 --latency_ms 6000

# --- Help ---------------------------------------------------------------------

## Show this help
help:
	@echo "chitin-esp-node build targets:"
	@echo ""
	@echo "  Setup (run once):"
	@echo "    make set-target        Set chip target to ESP32-S3"
	@echo ""
	@echo "  Build & Flash:"
	@echo "    make build             Build firmware image"
	@echo "    make flash             Flash to device (PORT=$(PORT))"
	@echo "    make flash-monitor     Flash + open serial monitor"
	@echo "    make monitor           Open serial monitor only"
	@echo "    make erase             Erase entire flash"
	@echo ""
	@echo "  Inspection:"
	@echo "    make size              Print firmware size summary"
	@echo "    make size-components   Print per-component size breakdown"
	@echo "    make menuconfig        Open Kconfig menu"
	@echo ""
	@echo "  Cleaning:"
	@echo "    make clean             Remove build artifacts"
	@echo "    make fullclean         Full clean (need set-target after)"
	@echo ""
	@echo "  Rust:"
	@echo "    make cbindgen          Regenerate C FFI header"
	@echo "    make test-rust         Run Rust unit tests on host"
	@echo ""
	@echo "  Test Concentrator:"
	@echo "    make test-concentrator          Run echo server on port 5555"
	@echo "    make test-concentrator-badcrc   With bad CRC injection"
	@echo "    make test-concentrator-latency  With 6s artificial latency"
	@echo ""
	@echo "  Variables:"
	@echo "    PORT=$(PORT)"
	@echo "    BAUD=$(BAUD)"
	@echo "    IDF_PATH=$(IDF_PATH)"
```

### Build Pipeline: What `make build` Does

When `make build` runs, `idf.py build` triggers the following in order:

1. **CMake configure** (first run only) — processes `CMakeLists.txt`, resolves ESP-IDF components, downloads managed components (LVGL, BSP) via `idf_component_manager`
2. **cbindgen** — generates `components/chitin_core/include/chitin_core.h` from Rust FFI source (triggered by CMake custom command in `components/chitin_core/CMakeLists.txt`)
3. **cargo build** — cross-compiles `chitin_core` to `xtensa-esp32s3-espidf`, producing `libchitin_core.a` (triggered by CMake custom command)
4. **C++ compilation** — compiles `main.cpp`, `wifi_station.cpp`, `display_ui.cpp`, links against `libchitin_core.a`, LVGL, BSP, and ESP-IDF components
5. **Linking** — produces `chitin-esp-node.elf`
6. **Image generation** — `esptool.py` converts ELF to flashable `.bin` files

Steps 2-3 are automatic via the CMake custom commands already defined in `components/chitin_core/CMakeLists.txt`. The developer does not need to run cargo or cbindgen manually.

### Output Artifacts

| File | Description | Flash Offset |
|------|-------------|-------------|
| `build/chitin-esp-node.bin` | Application firmware | `0x10000` (factory partition) |
| `build/bootloader/bootloader.bin` | Second-stage bootloader | `0x0` |
| `build/partition_table/partition-table.bin` | Partition table | `0x8000` |

`idf.py flash` (via `make flash`) handles flashing all three to the correct offsets automatically.

### Developer Workflow

First time after clone:

```bash
make set-target    # one-time: generates sdkconfig from defaults
make build         # full build: cmake + cbindgen + cargo + C++ + link
make flash-monitor # flash all binaries and open serial console
```

Iterative development:

```bash
make build         # incremental — only recompiles changed sources
make flash-monitor
```

Testing against the concentrator (in a second terminal):

```bash
make test-concentrator
```

### Implementation Notes for the Makefile

1. **`IDF_EXPORT` pattern**: Each recipe line that calls `idf.py` is prefixed with `. $(IDF_PATH)/export.sh 2>/dev/null;`. The `2>/dev/null` suppresses the "ESP-IDF environment already set up" message when the env is already sourced. The semicolon chains it so `idf.py` runs in the same shell with the env active.

2. **`PORT` auto-detection**: `$(firstword $(wildcard ...))` is evaluated by Make at parse time. If no device is plugged in, `PORT` will be empty and `idf.py` will print a helpful "no serial port found" error. The user can override: `make flash PORT=/dev/ttyUSB1`.

3. **No `sdkconfig` dependency**: The Makefile does not gate `build` on `set-target` because `idf.py build` already fails with a clear message if the target hasn't been set. Adding a Make-level dependency would require parsing `sdkconfig`, which is unnecessary complexity.

4. **`fullclean` also removes `managed_components/`**: The ESP-IDF component manager downloads LVGL and BSP into `managed_components/`. A full clean should remove these so the next build re-downloads them, ensuring a truly fresh state.

---

## 6. Dependencies

### ESP-IDF (C/C++ side)

- **ESP-IDF v5.1+** (required for stable ESP32-S3 + Rust interop)
- Built-in components: `esp_wifi`, `esp_event`, `nvs_flash`, `lwip`, `esp_netif`, `freertos`
- **LVGL** v8.3 via ESP-IDF component manager (`lvgl/lvgl`)
- **ESP-BOX-3 BSP** via component manager (`espressif/esp-box-3`)
- **esp_lcd** — SPI LCD driver (pulled in by BSP)
- **esp_timer** — LVGL tick source

### Rust side (Cargo.toml for `chitin_core`)

| Crate | Version | Purpose |
|-------|---------|---------|
| `network_transport` | path: `../../../network_transport` | Shared Frame struct, encode/decode, CRC-32 |
| `yamux` | 0.13 | Yamux protocol implementation |
| `esp-idf-sys` | 0.35, features: `["binstart"]` | Raw bindings to ESP-IDF C APIs |
| `futures` | 0.3, default-features=false, features: `["executor"]` | `block_on` for driving yamux async API |
| `log` | 0.4 | Logging |

### Rust-ESP32-S3 Toolchain

- **Target:** `xtensa-esp32s3-espidf` (std, via `esp-idf-sys`)
- Build Rust as a `staticlib` and link into the ESP-IDF project via CMake
- `cbindgen` 0.26 for generating the C header that `main.cpp` includes
- `esp-idf-sys` provides bindings to lwIP sockets, `esp_timer_get_time()`, FreeRTOS primitives

### Build Tools

- `idf.py` (ESP-IDF build system)
- `cargo` with `xtensa-esp32s3-espidf` target
- `cbindgen` for C header generation
- `idf_component_manager` for LVGL and BSP dependencies

---

## 7. Implementation Status & Remaining Work

### What Is Implemented (Phases 1-7 from v3.3.3)

All source files exist and the scaffold is complete:

| Phase | Description | Status | Notes |
|-------|-------------|--------|-------|
| 1 | Project scaffold & build system | **Done** | CMakeLists, sdkconfig, partitions, Cargo.toml, cbindgen |
| 2 | Display & UI (LVGL) | **Done** | `display_ui.cpp` — status bar, RTT panel, log panel, uptime timer |
| 3 | WiFi glue & Rust entry point | **Done** | `main.cpp`, `wifi_station.cpp`, `ffi.rs` with UiCallbacks/NodeConfig |
| 4 | TCP transport (Rust) | **Done** | `tcp_transport.rs` — lwIP sockets, Read/Write traits, timeouts |
| 5 | Yamux session (Rust) | **Needs fix** | `yamux_session.rs` — has a critical polling bug (see Section 8) |
| 6 | Ping/pong protocol (Rust) | **Done** | `ping_pong.rs` — interval, timeout, RTT rolling average, watchdog |
| 7 | Node main loop (Rust) | **Done** | `node.rs` — reconnect with exponential backoff (1s..30s) |
| 8 | Robustness & hardening | **Partial** | Watchdog and socket timeouts done; yamux shutdown has issues |
| -- | Test concentrator | **Done** | `tools/test_concentrator/` — ping/pong echo, bad CRC, latency injection |
| -- | Makefile | **Not done** | **THIS IS THE CURRENT TASK** — see Section 5 |

### What Remains (Ordered)

1. **Create Makefile** (Section 5) — **current task**
2. **Fix yamux connection polling** (critical — Section 8)
3. **Fix display RTT tracking** (Section 9.1)
4. **Fix minor issues** (Section 9.2-9.5)
5. **Build verification** — confirm `make build` succeeds end-to-end
6. **On-device integration testing** — verify all test criteria from Section 12
7. **Long-running stability testing** — 1-hour soak test

---

## 8. Critical Issue: Yamux Connection Polling

### The Problem

The `yamux` crate (0.13) is async-based. `Connection<TcpConnection>` implements `futures::Stream` and **must be continuously polled** to:

- Process incoming yamux frames (window updates, pings, data routing)
- Route data to/from individual `yamux::Stream` handles
- Handle yamux keepalives

The current `yamux_session.rs` polls the connection **only once** during `open_stream()` via `block_on(ctrl.open_stream())`. After the stream is opened, the connection is never polled again. This means:

- **Reads on `yamux::Stream` will hang** — incoming data is never routed from the TCP socket to the stream buffer because nobody is driving `Connection::next()`
- **Window updates are never sent** — the receiver never advertises available buffer space, so the sender eventually stalls
- **Yamux keepalives are ignored** — the concentrator may time out the session

### The Fix: Dedicated Connection Poller Thread

The node must run the connection poller in a dedicated FreeRTOS task:

```
+--- FreeRTOS Task A (node main loop) ---+   +--- FreeRTOS Task B (yamux poller) ---+
|                                         |   |                                       |
|  open stream via Control handle         |   |  loop {                                |
|  run ping/pong on the stream            |   |    block_on(connection.next())         |
|  (sync Read/Write on yamux::Stream)     |   |    // routes data, processes window   |
|                                         |   |    // updates, accepts new streams    |
|                                         |   |  }                                     |
+-----------------------------------------+   +---------------------------------------+
```

**Implementation plan for the fix:**

1. **Split `YamuxSession` into two parts:**
   - `YamuxSession::new()` takes the `TcpConnection`, creates the `Connection<TcpConnection>`, and extracts a `Control` handle.
   - `YamuxSession::start()` spawns a FreeRTOS task (via `esp_idf_sys::xTaskCreatePinnedToCore`, pinned to core 1) that runs a loop calling `block_on(connection.next())` to drive the mux.
   - `YamuxSession::open_stream()` uses `block_on(control.open_stream())` from the calling task.

2. **Thread safety:** `yamux::Connection` owned exclusively by poller thread. `yamux::Control` used from node main loop (it is `Clone` and thread-safe). Individual `yamux::Stream` handles used from node main loop.

3. **Shutdown:** `Drop` sets an `Arc<AtomicBool>` flag, calls `control.close()`, poller exits on next iteration.

4. **Stack size:** Poller task: 4KB. Node main task: 8KB+.

### Changes to `yamux_session.rs`

Replace the current implementation:

```rust
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct YamuxSession {
    control: yamux::Control,
    shutdown: Arc<AtomicBool>,
    poller_handle: Option</* FreeRTOS task handle */>,
}

impl YamuxSession {
    pub fn new(tcp: TcpConnection) -> Result<Self, YamuxError> {
        let config = /* ... */;
        let connection = Connection::new(tcp, config, Mode::Client);
        let control = connection.control();
        let shutdown = Arc::new(AtomicBool::new(false));

        let shutdown_clone = shutdown.clone();
        let poller_handle = spawn_poller_task(connection, shutdown_clone)?;

        Ok(YamuxSession { control, shutdown, poller_handle })
    }

    pub fn open_stream(&mut self) -> Result<YamuxStream, YamuxError> {
        let stream = futures::executor::block_on(self.control.open_stream())
            .map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;
        Ok(YamuxStream::new(stream))
    }
}

impl Drop for YamuxSession {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = futures::executor::block_on(self.control.close());
    }
}
```

The poller task function:

```rust
fn poller_task(mut connection: Connection<TcpConnection>, shutdown: Arc<AtomicBool>) {
    use futures::StreamExt;
    while !shutdown.load(Ordering::SeqCst) {
        match futures::executor::block_on(connection.next()) {
            Some(Ok(_stream)) => {
                log::warn!("Unexpected inbound yamux stream, dropping");
            }
            Some(Err(e)) => {
                log::error!("Yamux connection error: {}", e);
                break;
            }
            None => {
                log::info!("Yamux connection closed");
                break;
            }
        }
    }
}
```

---

## 9. Other Issues Found in Code Review

### 9.1 `display_ui.cpp`: RTT Average Never Resets

`rtt_sum` and `rtt_count` grow unboundedly. After thousands of pongs, the average becomes stale and `rtt_sum` could overflow `uint32_t`.

**Fix:** Change `ui_update_rtt` callback signature to `void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)` so Rust passes the authoritative rolling average and sequence number. Remove local tracking from `display_ui.cpp`.

### 9.2 `main.cpp`: WiFi Status Typo

Line 27: `ui_set_wifi_status("Disconnecting")` should be `"Disconnected"`.

### 9.3 `ping_pong.rs`: Timeout Not Actually Enforced via Yamux

The ping/pong handler relies on `SO_RCVTIMEO` on the underlying TCP socket. However, yamux owns the socket — `recv_frame()` reads from a `yamux::Stream`, which buffers data internally.

**Recommendation:** Test whether socket timeout propagates through yamux stream reads. If not, implement a FreeRTOS timer-based deadline.

### 9.4 `tcp_transport.rs`: Unused Import

Line 3: `SocketAddrV4` is imported but never used. `#![deny(warnings)]` will catch this.

### 9.5 `yamux_session.rs`: `Drop` May Deadlock

Current `Drop` calls `block_on(ctrl.close())`, which sends a GoAway frame. If the socket is dead, this blocks until `SO_SNDTIMEO` (10s). Acceptable for reconnect scenarios but should be documented.

---

## 10. Refined Implementation Steps (Remaining Work)

### Step 1: Create Makefile (CURRENT TASK)

**What to do:**
1. Create `Makefile` in the project root with the exact content from Section 5.
2. Verify targets work:

| Verification | Command | Expected Result |
|---|---|---|
| Help text | `make help` | Prints all targets and variables |
| Set target | `make set-target` | Produces `sdkconfig` with ESP32-S3 settings |
| Build | `make build` | Full pipeline: CMake -> cbindgen -> cargo -> C++ -> link -> .bin |
| Size report | `make size` | Prints text/data/bss breakdown, app < 4MB |

**What NOT to do in this step:**
- Do not modify any existing source files
- Do not fix the yamux or display bugs yet
- Do not attempt to flash (device may not be connected)

### Step 2: Fix Yamux Connection Polling (Next Priority)

This is the highest-priority code fix. Without it, the node cannot exchange data over yamux.

1. Refactor `yamux_session.rs` per Section 8.
2. Add poller task via `esp_idf_sys::xTaskCreatePinnedToCore` (core 1).
3. Add `Arc<AtomicBool>` shutdown flag.
4. Update `Drop` to signal shutdown and close the control handle.
5. **Test:** Run against the test concentrator. Verify ping/pong exchanges complete.

### Step 3: Fix Display RTT Tracking

1. Change `ui_update_rtt` callback signature to `void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)`.
2. Update `display_ui.cpp` to use passed values, removing local state.
3. Update `UiCallbacks` in `ffi.rs` and `chitin_core.h` to match.
4. Update `ping_pong.rs` to pass rolling average through callback.
5. Fix typo in `main.cpp` ("Disconnecting" -> "Disconnected").
6. Remove unused `SocketAddrV4` import in `tcp_transport.rs`.

### Step 4: Build Verification

1. Run `make build`. Fix any compilation errors.
2. Verify `#![deny(warnings)]` passes.
3. Verify `cbindgen` generates correct header with updated `ui_update_rtt` signature.
4. Run `make size` — firmware fits in 4MB factory partition.
5. Check `cargo build --target xtensa-esp32s3-espidf` finds `network_transport`.

### Step 5: On-Device Integration Testing

1. Flash: `make flash-monitor`
2. Second terminal: `make test-concentrator`
3. Verify: WiFi connects, TCP connects, ping/pong exchanges, RTT updates, reconnect on disconnect, bad CRC rejection, timeout detection.

### Step 6: Stability Testing

1. 1-hour continuous ping/pong.
2. Monitor free heap — stable +/-5%.
3. No LVGL glitches or mutex deadlocks.
4. Core isolation: LVGL on core 0 responsive while Rust blocks on core 1.

---

## 11. Display UI Design

### Screen Layout (320x240, landscape)

```
+---------------------------------------------+
| WiFi: Connected  TCP: Connected  Up: 5m     |  <- Status bar (24px)
+---------------------------------------------+
|                                             |
|  RTT: 12 ms    Avg: 15 ms    Seq: 00042    |  <- RTT panel (60px)
|  ########..........................  12/100  |  <- RTT bar
|                                             |
+---------------------------------------------+
| > Ping #42 sent (ts=1712930412)             |  <- Log panel (156px)
| < Pong #42 recv RTT=12ms                   |
| > Ping #43 sent (ts=1712930422)             |
| < Pong #43 recv RTT=14ms                   |
| ! Timeout on #44, reconnecting...           |
| > TCP reconnected                           |
| > Ping #45 sent (ts=1712930445)             |
| < Pong #45 recv RTT=11ms                   |
+---------------------------------------------+
```

### Widget Breakdown

| Widget | LVGL Type | Update Source |
|--------|-----------|--------------|
| WiFi status | `lv_label` | C++ WiFi event handler |
| TCP/yamux status | `lv_label` | Rust via `set_connection_status` callback |
| Uptime | `lv_label` | LVGL timer (1s, C++ side) |
| RTT value | `lv_label` | Rust via `update_rtt` callback |
| RTT average | `lv_label` | Rust via `update_rtt` callback (rolling avg from Rust) |
| Sequence counter | `lv_label` | Rust via `update_rtt` callback |
| RTT bar | `lv_bar` | Rust via `update_rtt` callback (scaled 0-100ms) |
| Log area | `lv_textarea` (read-only) | Rust via `log` callback |

### Threading Model

- **Core 0**: LVGL task (`lv_timer_handler()` loop, 5ms period), touch input polling.
- **Core 1**: Rust node main loop (TCP connect, ping/pong) + yamux poller task.
- **Synchronization**: UI update callbacks acquire BSP-provided LVGL mutex (`bsp_display_lock`/`bsp_display_unlock`) before modifying widgets.

---

## 12. Verification & Test Criteria

### Unit Tests (Rust, run on host)

| Test | Criteria |
|------|----------|
| Frame round-trip | `Frame::decode(frame.encode())` recovers original fields |
| Ping/pong handler | Mock stream echoes ping->pong; handler computes correct RTT |
| Ping timeout | Mock stream that never responds; handler returns `Err(Timeout)` |
| Sequence tracking | Ping sequence increments monotonically; out-of-order pong logged and discarded |
| RTT rolling average | After 10 pongs, average reflects last 10 values only |
| Yamux stream open/close | Open 3 streams, send a frame on each, receive correctly |
| Reconnect backoff | Delays follow 1s, 2s, 4s, 8s, 16s, 30s, 30s... pattern |

### Integration Tests (on-device)

| Test | Criteria |
|------|----------|
| WiFi connect | Node obtains IP within 10s of boot; display shows "Connected" |
| TCP connect | Node connects to concentrator; display updates |
| Yamux handshake | Session established (no protocol errors) |
| Ping/pong exchange | 5+ consecutive cycles with matching sequence numbers; RTT displayed |
| Round-trip timing | RTT < 500ms on local network |
| Reconnect on disconnect | Concentrator drops -> backoff -> reconnects -> resumes ping/pong |
| Checksum rejection | Bad CRC frame logged and discarded |
| Display stability | 1 hour, no glitches, no LVGL mutex deadlocks |
| Long-running stability | 1 hour, free heap stable +/-5% |
| Core isolation | LVGL on core 0 unaffected by Rust blocking on core 1 |
| Yamux poller survives disconnect | Poller task exits cleanly on TCP drop; no leaked threads after reconnect |

### Build Verification

| Check | Criteria |
|-------|----------|
| `make build` | Zero warnings (C++: `-Werror`, Rust: `#![deny(warnings)]`) |
| `make test-rust` | All Rust unit tests pass |
| `make size` | Firmware fits in 4MB app partition |
| RAM usage | Free heap after init > 80KB |
| PSRAM usage | LVGL frame buffers in PSRAM (verify via `heap_caps_get_info()`) |

### Test Concentrator

Located in `tools/test_concentrator/`. Capabilities:
- Listens on TCP port (default 5555)
- Accepts yamux connections (as server)
- Echoes ping frames as pong frames using `network_transport::Frame`
- `--latency_ms N` — artificial delay before each pong
- `--bad-crc-every N` — sends a corrupted frame every N pongs
- Uses the same `network_transport` crate (shared dependency)

---

## 13. ESP32-S3-BOX-3 Specific Configuration

### sdkconfig.defaults.esp32s3

```
# Flash
CONFIG_ESPTOOLPY_FLASHSIZE_16MB=y
CONFIG_ESPTOOLPY_FLASHMODE_QIO=y
CONFIG_ESPTOOLPY_FLASHFREQ_80M=y

# PSRAM (Octal)
CONFIG_SPIRAM=y
CONFIG_SPIRAM_MODE_OCT=y
CONFIG_SPIRAM_SPEED_80M=y

# LVGL memory -- use PSRAM for frame buffers
CONFIG_LV_USE_MALLOC=2
CONFIG_LV_MEM_CUSTOM=y

# Display
CONFIG_LV_HOR_RES_MAX=320
CONFIG_LV_VER_RES_MAX=240
CONFIG_LV_COLOR_DEPTH_16=y
```

### BSP Integration

The `espressif/esp-box-3` BSP component handles:
- SPI bus init for the ILI9341 display
- Backlight PWM
- I2C init for the TT21100 touch controller
- `bsp_display_start()` — one-call LCD + LVGL init
- `bsp_display_lock()` / `bsp_display_unlock()` — LVGL mutex

We call BSP functions; we do not configure SPI/I2C pins manually.

### Partition Table (16MB flash)

```csv
# Name,   Type, SubType, Offset,   Size,     Flags
nvs,      data, nvs,     0x9000,   0x6000,
phy_init, data, phy,     0xf000,   0x1000,
factory,  app,  factory, 0x10000,  0x400000,
ota_0,    app,  ota_0,   0x410000, 0x400000,
storage,  data, fat,     0x810000, 0x7F0000,
```

---

## 14. Decisions (Previously Open Questions, Now Resolved)

| # | Question | Decision | Rationale |
|---|----------|----------|-----------|
| 1 | `network_transport` crate location | Path dependency: `path = "../../../network_transport"` | Lives at `/Users/tmeade/chitin-projects/network_transport`, a sibling directory. |
| 2 | `yamux` crate async vs sync | `futures::executor::block_on` | Simplest for a single-connection node. |
| 3 | WiFi credentials | Hardcoded in `node_config.h` | `WIFI_SSID="chitin-net"`, `WIFI_PASSWORD="changeme"`. |
| 4 | Concentrator address | Hardcoded IP:port in `node_config.h` | `CONCENTRATOR_IP="192.168.1.100"`, `CONCENTRATOR_PORT=5555`. |
| 5 | Yamux role | ESP32 is the yamux **client** (dialer) | Node initiates TCP and opens streams. |
| 6 | LVGL version | v8.3 | Stable, well-supported by BOX-3 BSP. |
| 7 | Touch input | Initialized via BSP, not used | Future: tap to force ping, swipe to scroll logs. |
| 8 | `esp-idf-sys` build integration | External ESP-IDF (bindings-only mode) | `idf.py` drives build. `esp-idf-sys` with `features = ["binstart"]` generates bindings only. |
| 9 | Build UX | Makefile wrapping `idf.py` | `make build`, `make flash`, `make flash-monitor`. |

---

## 15. Risk Register

| Risk | Likelihood | Impact | Mitigation |
|------|-----------|--------|------------|
| `yamux` 0.13 `Connection::next()` blocks indefinitely when TCP socket is dead | Medium | Poller thread hangs | `SO_RCVTIMEO` (10s) on TCP socket. If insufficient, add watchdog on poller thread. |
| `block_on` executor doesn't handle yamux `Waker` correctly on ESP-IDF | Low | Stream operations hang | `futures::executor::block_on` is minimal. Fallback: `smol::block_on` or custom `Waker`. |
| LVGL mutex contention causes UI stutter | Low | Log updates delay rendering | UI callbacks are infrequent (~10s). Mutex hold time is microseconds. |
| `network_transport` path dependency breaks on CI/other machines | Medium | Build fails | Document expected layout. Long-term: private registry or git dependency. |
| Firmware exceeds 4MB app partition | Low | Won't flash | Monitor with `make size`. |
| FreeRTOS task stack overflow | Medium | Watchdog reset / crash | Start with 8KB stacks, tune with `uxTaskGetStackHighWaterMark()`. |
| `IDF_PATH` not set or `export.sh` not sourced | Medium | Build fails | Makefile auto-sources `export.sh`. Help target documents prerequisites. |
