# Implementation Plan: chitin-esp-node (sharp-apex v3.3.3)

## 1. Project Overview

Build an ESP32-S3-BOX-3 firmware node using ESP-IDF that:

- Connects to a concentrator over TCP
- Multiplexes the TCP connection using the yamux protocol
- Exchanges 16-byte frames over yamux streams using the shared `network_transport::Frame` format
- Implements a ping/pong heartbeat mechanism
- Displays connection status, RTT, and diagnostics on the BOX-3's built-in LCD via LVGL
- **All application logic lives in Rust** — C++ is only used as a thin glue layer for ESP-IDF WiFi init and BSP/LVGL display setup

The node acts as a yamux **client** — it initiates the TCP connection and opens streams to the concentrator (yamux server).

**Key change from v3.3:** Ping/pong logic, TCP socket management, reconnection, and all protocol handling move from C++ into Rust. The C++ layer becomes a ~100-line shim: `app_main()` initializes WiFi and the display, then hands control to Rust. Rust drives the entire node lifecycle and calls back into C++ only for UI updates.

---

## 2. Architecture

```
┌────────────────────────────────────────────────────────────┐
│  ESP32-S3-BOX-3 Node                                       │
│                                                            │
│  ┌─────────────────────────────────────┐  ┌────────────┐  │
│  │          Rust (chitin_core)         │  │ C++ Glue   │  │
│  │                                     │  │            │  │
│  │  ┌─────────────┐  ┌──────────────┐  │  │ WiFi init  │  │
│  │  │  ping/pong  │  │  reconnect   │  │  │ BSP init   │  │
│  │  │  handler    │  │  logic       │  │  │ LVGL setup │  │
│  │  ├─────────────┤  ├──────────────┤  │  │ UI update  │  │
│  │  │  Yamux Session + Streams      │  │  │ callbacks  │  │
│  │  ├───────────────────────────────┤  │  │            │  │
│  │  │  Frame Codec (network_transport) │  └──────┬─────┘  │
│  │  ├───────────────────────────────┤  │         │ SPI    │
│  │  │  TCP Transport (lwIP sockets) │  │  ┌──────┴─────┐  │
│  │  └───────────────┬───────────────┘  │  │ ILI9341 LCD│  │
│  └──────────────────┼──────────────────┘  │ (320×240)  │  │
│                     │                     └────────────┘  │
│                     │ WiFi (managed by C++ glue)          │
└─────────────────────┼────────────────────────────────────┘
                      │
                ┌─────┴─────┐
                │Concentrator│
                └───────────┘
```

### Layer Responsibilities

| Layer | Language | Role |
|-------|----------|------|
| **C++ Glue (`main/`)** | C++ | WiFi STA init, BSP display init, LVGL task, expose UI update callbacks to Rust via FFI |
| **Node Logic** | Rust | Ping/pong protocol, RTT tracking, reconnection, task orchestration — **all application logic** |
| **Yamux session** | Rust | Stream multiplexing over a single TCP socket |
| **Frame codec** | Rust (`network_transport`) | Encode/decode 16-byte frames — **shared crate, not reimplemented** |
| **TCP transport** | Rust (via `esp-idf-sys` or raw `lwip` FFI) | BSD socket connect/read/write, called from Rust |

### FFI Boundary

The FFI boundary is deliberately narrow. Data flows in **both directions** across it:

**C++ → Rust (one call):**
- `chitin_node_run(callbacks)` — C++ calls this after WiFi is up; Rust takes over and never returns (runs the node main loop). The `callbacks` struct provides function pointers for UI updates.

**Rust → C++ (callbacks):**
- `ui_set_wifi_status(status: *const c_char)`
- `ui_set_connection_status(status: *const c_char)`
- `ui_update_rtt(rtt_ms: u32)`
- `ui_log(line: *const c_char)`

Rust also calls lwIP socket functions directly (via `esp-idf-sys` bindings or raw `extern "C"` declarations for `socket()`, `connect()`, `send()`, `recv()`, `close()`).

### 16-Byte Frame Format (from `network_transport::Frame`)

This project uses the `network_transport` crate's `Frame` type directly. The wire format is:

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

**We do NOT redefine this format.** The `network_transport` crate owns the `Frame` struct, its `encode()`/`decode()` methods, CRC-32 logic, and message type constants. Our Rust component depends on `network_transport` as a Cargo dependency.

**Message types (defined by `network_transport`):**

| Value | Name | Direction | Payload semantics |
|-------|------|-----------|-------------------|
| `0x01` | Ping | node → concentrator | Sender's timestamp (truncated ms, u32 big-endian) |
| `0x02` | Pong | concentrator → node | Echo of ping's payload (same timestamp) |
| `0x03` | Data | bidirectional | Application-defined 4-byte value |

Additional message types (0x04–0xFF) are reserved for future use.

---

## 3. Target Hardware: ESP32-S3-BOX-3

The ESP32-S3-BOX-3 is an Espressif development kit with:

| Feature | Detail |
|---------|--------|
| **SoC** | ESP32-S3 (dual-core Xtensa LX7, 240 MHz) |
| **Flash** | 16 MB Quad SPI |
| **PSRAM** | 8 MB Octal SPI |
| **Display** | 2.4" ILI9341 LCD, 320×240, SPI interface |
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
├── CMakeLists.txt                  # Top-level ESP-IDF project CMake
├── sdkconfig.defaults              # Default Kconfig values (WiFi, lwIP, etc.)
├── sdkconfig.defaults.esp32s3     # S3-specific overrides (PSRAM, flash, etc.)
├── partitions.csv                  # Partition table (16MB flash layout)
│
├── main/
│   ├── CMakeLists.txt              # Component registration for main
│   ├── main.cpp                    # app_main(): WiFi init, BSP init, call into Rust
│   ├── wifi_station.h / .cpp       # WiFi STA init helpers (C++ stays here — ESP-IDF API)
│   ├── display_ui.h / .cpp         # LVGL UI: status screen, RTT, log tail
│   └── node_config.h               # Compile-time config (SSID, password, IP, port)
│
├── components/
│   └── chitin_core/                # Rust component — ALL node logic
│       ├── CMakeLists.txt          # Builds Rust lib, links into ESP-IDF
│       ├── Cargo.toml              # Depends on network_transport + yamux
│       ├── cbindgen.toml           # Generate C header from Rust
│       ├── include/
│       │   └── chitin_core.h       # Auto-generated C FFI header
│       └── src/
│           ├── lib.rs              # Crate root, re-exports
│           ├── ffi.rs              # #[no_mangle] extern "C" entry point + callback types
│           ├── node.rs             # Node main loop: connect, run yamux, ping/pong, reconnect
│           ├── ping_pong.rs        # Ping/pong protocol: send pings, match pongs, compute RTT
│           ├── tcp_transport.rs    # TCP socket wrappers (connect/read/write via lwIP)
│           ├── yamux_session.rs    # Yamux session wrapper
│           └── yamux_stream.rs     # Per-stream read/write abstraction
│
├── tools/
│   └── test_concentrator/          # Test server for validating the node
│       ├── Cargo.toml
│       └── src/
│           └── main.rs
│
├── SPEC_sharp-apex.md
├── PLAN_sharp-apex_3_3_3.md        # This file
└── chitin-coder.json
```

**Changes from v3.3:**
- **Removed `ping_pong.h/.cpp`** — ping/pong logic is now in `ping_pong.rs`.
- **Removed `tcp_transport.h/.cpp`** — TCP socket handling is now in `tcp_transport.rs`.
- **Added `node.rs`** — Rust-side node main loop that orchestrates connect → yamux → ping/pong → reconnect.
- **Added `ping_pong.rs`** — Rust module for the ping/pong protocol and RTT computation.
- **Added `tcp_transport.rs`** — Rust wrappers around lwIP BSD sockets.
- **`main.cpp` is now minimal** — WiFi init, BSP init, then a single FFI call into Rust.
- **No `ffi.rs` frame wrappers** — Rust code calls `network_transport::Frame` directly; no need to expose frame encode/decode over FFI since C++ never touches frames.

---

## 5. Dependencies

### ESP-IDF (C/C++ side)

- **ESP-IDF v5.1+** (required for stable ESP32-S3 + Rust interop)
- Built-in components: `esp_wifi`, `esp_event`, `nvs_flash`, `lwip`, `esp_netif`, `freertos`
- **LVGL** via ESP-IDF component manager (`lvgl/lvgl` v8.3+ or v9.x)
- **ESP-BOX-3 BSP** via component manager (`espressif/esp-box-3`) — handles LCD/touch init, provides `bsp_display_start()` and LVGL tick integration
- **esp_lcd** — SPI LCD driver (pulled in by BSP)
- **esp_timer** — LVGL tick source

### Rust side (Cargo.toml for `chitin_core`)

| Crate | Purpose |
|-------|---------|
| `network_transport` | **Shared** Frame struct, encode/decode, CRC-32 — path or git dependency to the chitin ecosystem crate |
| `yamux` (0.13+) | Yamux protocol implementation |
| `esp-idf-sys` | Raw bindings to ESP-IDF C APIs (lwIP sockets, `esp_timer_get_time`, FreeRTOS `vTaskDelay`) |
| `log` | Logging (bridge to ESP-IDF `esp_log` via `esp-idf-sys`) |

**Note:** Since `yamux` requires `std` and we need lwIP socket access from Rust, we use the **`std` approach** via `esp-idf-sys`. The Rust target is `xtensa-esp32s3-espidf`, not `xtensa-esp32s3-none-elf`. This gives Rust full access to ESP-IDF APIs including sockets, timers, and FreeRTOS primitives.

### Rust–ESP32-S3 Toolchain

- **Target:** `xtensa-esp32s3-espidf` (std, via `esp-idf-sys`)
- Build Rust as a `staticlib` and link into the ESP-IDF project via CMake.
- `cbindgen` for generating the C header that `main.cpp` includes.
- The `esp-idf-sys` crate provides bindings to lwIP (`socket`, `connect`, `send`, `recv`, `close`, `setsockopt`), `esp_timer_get_time()`, FreeRTOS (`vTaskDelay`, `xTaskCreate`), and `ESP_LOG*` macros.

### Build Tools

- `idf.py` (ESP-IDF build system)
- `cargo` with `xtensa-esp32s3-espidf` target
- `cbindgen` for C header generation
- `idf_component_manager` for LVGL and BSP dependencies

---

## 6. Step-by-Step Implementation

### Phase 1: Project Scaffold & Build System

1. **Create top-level `CMakeLists.txt`** — standard ESP-IDF project boilerplate. Set `EXTRA_COMPONENT_DIRS` to include `components/`. Target: `esp32s3`.
2. **Create `main/CMakeLists.txt`** — register main component with `idf_component_register(SRCS main.cpp wifi_station.cpp display_ui.cpp INCLUDE_DIRS . REQUIRES esp_wifi esp_event nvs_flash lwip esp_lcd esp_timer chitin_core)`. Add `idf_component.yml` to pull LVGL and BSP from the component registry.
3. **Create `sdkconfig.defaults`** — WiFi STA mode, lwIP socket API, log level.
4. **Create `sdkconfig.defaults.esp32s3`** — enable Octal PSRAM (`CONFIG_SPIRAM=y`, `CONFIG_SPIRAM_MODE_OCT=y`), set flash to QIO 80MHz, 16MB flash size, appropriate partition table.
5. **Create `partitions.csv`** — partition layout for 16MB flash: factory app (4MB), OTA_0 (4MB), NVS (24KB), PHY (4KB), remaining for storage.
6. **Create `components/chitin_core/` scaffold** — `Cargo.toml` with `network_transport` and `esp-idf-sys` dependencies, `crate-type = ["staticlib"]`, target `xtensa-esp32s3-espidf`, `cbindgen.toml`, `CMakeLists.txt` that invokes `cargo build` and links the `.a`.
7. **Verify**: `idf.py set-target esp32s3 && idf.py build` succeeds with an empty `app_main()` and a Rust lib that exports a single trivial FFI function (`chitin_hello() -> i32`).

### Phase 2: Display & UI Foundation (C++ / LVGL)

8. **Initialize BSP and display** — in `main.cpp`, call `bsp_display_start()` from the ESP-BOX-3 BSP. This sets up the ILI9341 SPI LCD, backlight, and LVGL tick timer. Acquire the LVGL mutex before any UI calls.
9. **Implement `display_ui.cpp`** — create the initial UI layout:
   - **Status bar** (top): WiFi state icon/text, connection state ("Disconnected" / "Connecting" / "Connected"), uptime.
   - **RTT panel** (middle): Last RTT value in ms, rolling average, a simple bar chart or label showing recent RTT history (last 10 values).
   - **Log panel** (bottom): Scrolling text area showing the last ~8 log lines (ping sent, pong received, errors, reconnects).
   - Use LVGL `lv_label`, `lv_textarea`, and `lv_chart` (or `lv_bar`) widgets. Keep it simple — no custom themes.
10. **Expose update functions** — `display_ui.h` provides C-linkage functions (declared `extern "C"`) so Rust can call them via function pointers:
    - `ui_init(void)` — creates the screen layout.
    - `ui_set_wifi_status(const char* status)` — updates WiFi state text.
    - `ui_set_connection_status(const char* status)` — updates TCP/yamux state.
    - `ui_update_rtt(uint32_t rtt_ms)` — updates RTT display and chart.
    - `ui_log(const char* line)` — appends a line to the log panel.
    - All functions are thread-safe: they acquire the LVGL mutex internally (or post to the LVGL task via a queue).
11. **Wire LVGL task** — a dedicated FreeRTOS task calls `lv_timer_handler()` every 5–10ms. Pin to core 0 (networking tasks on core 1) to avoid contention.
12. **Verify**: Device boots, display shows the status screen with "Disconnected" state. Touch input registers (for future use).

### Phase 3: WiFi Glue & Rust Entry Point (C++ / Rust)

13. **Implement `wifi_station.cpp`** — initialize NVS, `esp_netif`, `esp_event_loop`, configure WiFi STA with SSID/password from `node_config.h`, connect, wait for IP via event group bits. Call `ui_set_wifi_status()` on state changes.
14. **Define the FFI callback struct** — in `ffi.rs`, define:
    ```rust
    #[repr(C)]
    pub struct UiCallbacks {
        pub set_wifi_status: extern "C" fn(*const c_char),
        pub set_connection_status: extern "C" fn(*const c_char),
        pub update_rtt: extern "C" fn(u32),
        pub log: extern "C" fn(*const c_char),
    }
    ```
    And the entry point:
    ```rust
    #[no_mangle]
    pub extern "C" fn chitin_node_run(config: *const NodeConfig, callbacks: *const UiCallbacks) -> !
    ```
    Where `NodeConfig` is a `#[repr(C)]` struct carrying the concentrator IP, port, and ping interval (passed from `node_config.h` values).
15. **Wire `main.cpp`** — after WiFi connects and display is initialized:
    ```cpp
    UiCallbacks cb = {
        .set_wifi_status = ui_set_wifi_status,
        .set_connection_status = ui_set_connection_status,
        .update_rtt = ui_update_rtt,
        .log = ui_log,
    };
    NodeConfig cfg = { .ip = CONCENTRATOR_IP, .port = CONCENTRATOR_PORT, .ping_interval_ms = PING_INTERVAL_MS };
    chitin_node_run(&cfg, &cb);  // never returns
    ```
16. **Verify**: Build succeeds. `chitin_node_run` is a stub that calls `callbacks.log("Rust node started")` and loops. Display shows the log line.

### Phase 4: TCP Transport (Rust)

17. **Implement `tcp_transport.rs`** — Rust module that wraps lwIP BSD sockets via `esp-idf-sys`:
    - `TcpConnection::connect(ip: &str, port: u16) -> Result<TcpConnection, Error>` — creates a socket, connects to the concentrator, sets `SO_KEEPALIVE` and `TCP_NODELAY`.
    - `TcpConnection::send(&self, buf: &[u8]) -> Result<usize, Error>` — wraps `lwip_send`.
    - `TcpConnection::recv(&self, buf: &mut [u8]) -> Result<usize, Error>` — wraps `lwip_recv`.
    - `TcpConnection::close(self)` — wraps `lwip_close`.
    - Implements `std::io::Read` and `std::io::Write` traits so it can be passed directly to the `yamux` crate (which requires `Read + Write` on its underlying transport).
18. **Verify**: From `chitin_node_run`, connect to a test server (`nc -l 5555`), send "hello", receive echo. Log via callback. Display shows "Connected".

### Phase 5: Yamux Session (Rust)

19. **Implement `yamux_session.rs`** — wrap the `yamux` crate's `Connection<TcpConnection>`:
    - `YamuxSession::new(conn: TcpConnection, mode: Mode) -> YamuxSession` — creates a yamux client session over the TCP connection.
    - `YamuxSession::open_stream() -> Result<YamuxStream, Error>` — opens a new outbound stream.
    - `YamuxSession::poll()` — drives the yamux state machine (processes incoming frames, handles window updates, keep-alives).
    - The session owns the `TcpConnection` — Rust controls the full I/O path.
20. **Implement `yamux_stream.rs`** — thin wrapper around a yamux stream handle:
    - `YamuxStream::send_frame(&mut self, frame: &Frame) -> Result<(), Error>` — encodes the frame via `network_transport::Frame::encode()` and writes 16 bytes to the yamux stream.
    - `YamuxStream::recv_frame(&mut self) -> Result<Frame, Error>` — reads exactly 16 bytes from the yamux stream, decodes via `network_transport::Frame::decode()`.
21. **Verify**: Host-side integration test — two yamux endpoints in a Rust test, send/receive frames over an in-memory transport.

### Phase 6: Ping/Pong Protocol (Rust)

22. **Implement `ping_pong.rs`** — the heartbeat protocol, entirely in Rust:
    - `PingPongHandler::new(interval_ms: u32, timeout_ms: u32, callbacks: &UiCallbacks) -> Self` — stores config and callback pointers.
    - `PingPongHandler::run(&mut self, stream: &mut YamuxStream) -> Result<(), Error>` — main loop:
      - Every `interval_ms`, constructs a ping frame: `Frame::new(MsgType::Ping, stream_id, sequence, timestamp_payload)` using `network_transport`. Gets timestamp via `esp_timer_get_time() / 1000` (from `esp-idf-sys`), truncated to u32.
      - Sends via `stream.send_frame()`.
      - Calls `callbacks.log("Ping #N sent (ts=T)")`.
      - Listens for pong frames on the same stream with a `timeout_ms` deadline (use `setsockopt(SO_RCVTIMEO)` on the underlying socket or a FreeRTOS timer).
      - On pong received: validates sequence match, computes RTT = `current_ms - pong.payload`. Calls `callbacks.update_rtt(rtt)` and `callbacks.log("Pong #N recv RTT=Xms")`.
      - On timeout: calls `callbacks.set_connection_status("Timeout")`, returns `Err(Timeout)` to trigger reconnect in the node loop.
    - Maintains rolling RTT average (last 10) internally — passes individual RTT values to the UI, which computes its own display average.
23. **Verify**: Unit test on host — mock stream that echoes ping→pong, verify RTT computation and sequence tracking. Callbacks replaced with test stubs.

### Phase 7: Node Main Loop & Reconnection (Rust)

24. **Implement `node.rs`** — the top-level node lifecycle, entirely in Rust:
    ```rust
    pub fn run(config: &NodeConfig, callbacks: &UiCallbacks) -> ! {
        let mut backoff_ms = 1000u32;
        loop {
            callbacks.set_connection_status("Connecting...");
            match TcpConnection::connect(&config.ip, config.port) {
                Ok(conn) => {
                    backoff_ms = 1000; // reset on success
                    callbacks.set_connection_status("Connected");
                    callbacks.log("TCP connected");

                    let mut session = YamuxSession::new(conn, Mode::Client);
                    match session.open_stream() {
                        Ok(mut stream) => {
                            let mut handler = PingPongHandler::new(
                                config.ping_interval_ms, 5000, callbacks
                            );
                            // This blocks until error/timeout
                            if let Err(e) = handler.run(&mut stream) {
                                callbacks.log(&format!("Session error: {}", e));
                            }
                        }
                        Err(e) => callbacks.log(&format!("Stream error: {}", e)),
                    }
                }
                Err(e) => {
                    callbacks.log(&format!("Connect failed: {}", e));
                }
            }

            // Reconnect with exponential backoff
            callbacks.set_connection_status(&format!("Reconnecting in {}s", backoff_ms / 1000));
            vTaskDelay(backoff_ms / portTICK_PERIOD_MS);
            backoff_ms = (backoff_ms * 2).min(30_000);
        }
    }
    ```
    - Uses FreeRTOS `vTaskDelay` via `esp-idf-sys` for backoff sleeps.
    - The `-> !` return type reflects that this function loops forever (matching the `chitin_node_run` FFI signature).
    - All status updates flow through the `UiCallbacks` function pointers back to the C++ LVGL layer.
25. **Wire `chitin_node_run` in `ffi.rs`** — the `extern "C"` entry point simply unpacks the C structs and calls `node::run()`.
26. **Verify**: Run against the test concentrator. Confirm:
    - TCP connects, yamux session established, ping/pong exchanges visible on LCD.
    - Kill concentrator → display shows "Reconnecting in 1s" → "Reconnecting in 2s" → ... → reconnects when concentrator restarts.
    - RTT values displayed and updated on each pong.

### Phase 8: Robustness & Hardening

27. **Watchdog** — enable ESP-IDF task watchdog. The Rust node loop must call `esp_task_wdt_reset()` (via `esp-idf-sys`) periodically — at minimum once per ping cycle. If the loop blocks too long (e.g., stuck socket read), the watchdog resets the system.
28. **Socket timeouts** — `tcp_transport.rs` sets `SO_RCVTIMEO` and `SO_SNDTIMEO` on the socket (e.g., 10s). This prevents indefinite blocking in `recv()` when the concentrator disappears without a TCP RST.
29. **Display resilience** — LVGL task runs on core 0, Rust node task runs on core 1. The UI callback functions acquire the BSP-provided LVGL mutex before touching widgets. If the mutex is contended, the Rust side briefly blocks — acceptable since UI updates are infrequent (once per ping cycle). The LVGL task must never call into Rust.
30. **Graceful yamux shutdown** — on error, `YamuxSession::drop()` sends a yamux GoAway frame if the socket is still writable, then closes the TCP connection. Best-effort; errors during shutdown are logged and ignored.
31. **Verify**: Kill the test concentrator mid-session, confirm the node detects failure (display shows "Disconnected"), reconnects when the concentrator comes back (display shows "Connected"), and resumes ping/pong with RTT updates. Run for 1 hour — heap usage stable ±5%.

---

## 7. Display UI Design

### Screen Layout (320×240, landscape)

```
┌─────────────────────────────────────────────┐
│ WiFi: Connected ▪ TCP: Connected ▪ Up: 5m   │  ← Status bar (24px)
├─────────────────────────────────────────────┤
│                                             │
│  RTT: 12 ms    Avg: 15 ms    Seq: 00042    │  ← RTT panel (60px)
│  ████████░░░░░░░░░░░░░░░░░░░░░░░░  12/100  │  ← RTT bar
│                                             │
├─────────────────────────────────────────────┤
│ > Ping #42 sent (ts=1712930412)             │  ← Log panel (remaining)
│ < Pong #42 recv RTT=12ms                   │
│ > Ping #43 sent (ts=1712930422)             │
│ < Pong #43 recv RTT=14ms                   │
│ ! Timeout on #44, reconnecting...           │
│ > TCP reconnected                           │
│ > Ping #45 sent (ts=1712930445)             │
│ < Pong #45 recv RTT=11ms                   │
└─────────────────────────────────────────────┘
```

### Widget Breakdown

| Widget | LVGL Type | Update Frequency |
|--------|-----------|-----------------|
| WiFi status | `lv_label` | On WiFi event (from C++ WiFi handler) |
| TCP/yamux status | `lv_label` | On connect/disconnect (from Rust via callback) |
| Uptime | `lv_label` | Every 1s (via LVGL timer, C++ side) |
| RTT value | `lv_label` | On each pong received (from Rust via callback) |
| RTT average | `lv_label` | On each pong received (from Rust via callback) |
| Sequence counter | `lv_label` | On each ping sent (from Rust via `ui_log`) |
| RTT bar | `lv_bar` | On each pong received (scaled 0–100ms) |
| Log area | `lv_textarea` (read-only) | On each event (from Rust via callback) |

### Threading Model

- **Core 0**: LVGL task (`lv_timer_handler()` loop, 5ms period), touch input polling. Uptime label updated via LVGL timer callback (pure C++, no Rust involvement).
- **Core 1**: Rust node task (TCP connect, yamux, ping/pong — all in one FreeRTOS task spawned from `app_main`). WiFi event handler also runs here (C++, fires during WiFi init before Rust takes over).
- **Synchronization**: UI update callbacks (called from Rust on core 1) acquire the BSP-provided LVGL mutex before modifying widgets. This is the only shared state between the two cores.

---

## 8. Verification & Test Criteria

### Unit Tests (Rust, run on host)

| Test | Criteria |
|------|----------|
| Frame round-trip | `Frame::decode(frame.encode())` recovers original fields (tests `network_transport` integration) |
| Ping/pong handler | Mock stream echoes ping→pong; handler computes correct RTT and calls update_rtt callback |
| Ping timeout | Mock stream that never responds; handler returns `Err(Timeout)` after deadline |
| Sequence tracking | Ping sequence increments monotonically; out-of-order pong is logged and discarded |
| RTT rolling average | After 10 pongs, average reflects last 10 values only |
| Yamux stream open/close | Open 3 streams, send a frame on each, receive correctly, close without error |
| Yamux backpressure | Sending faster than consumer reads does not panic or corrupt data |
| Reconnect backoff | Node loop reconnect delays follow 1s, 2s, 4s, 8s, 16s, 30s, 30s... pattern |

### Integration Tests (on-device)

| Test | Criteria |
|------|----------|
| WiFi connect | Node obtains IP within 10s of boot; display shows "Connected" |
| TCP connect | Node connects to concentrator; display updates to "Connected" |
| Yamux handshake | Yamux session established (no protocol errors in logs) |
| Ping/pong exchange | At least 5 consecutive ping/pong cycles with matching sequence numbers; RTT displayed on LCD |
| Round-trip timing | RTT < 500ms on local network, displayed on screen |
| Reconnect on disconnect | After concentrator drops: display shows "Reconnecting in 1s" → backs off → "Connected"; ping/pong resumes |
| Checksum rejection | Concentrator sends frame with bad CRC; node logs warning (via display log panel) and discards |
| Display stability | LVGL rendering stable for 1 hour, no visual glitches, no LVGL mutex deadlocks |
| Long-running stability | 1 hour continuous ping/pong; free heap stable ±5%; no display memory leaks |
| Core isolation | LVGL on core 0 does not stall when Rust blocks on network I/O on core 1 |

### Build Verification

| Check | Criteria |
|-------|----------|
| `idf.py build` | Compiles with zero warnings (`-Werror` for C++, `#![deny(warnings)]` for Rust) |
| `cargo test` (host) | All Rust unit tests pass (ping/pong, frame, yamux, reconnect logic) |
| Flash size | Firmware fits in 4MB app partition (out of 16MB total flash) |
| RAM usage | Free heap after WiFi+yamux+LVGL init > 80KB (LVGL + PSRAM helps) |
| PSRAM usage | LVGL frame buffers allocated in PSRAM, verified via `heap_caps_get_info()` |

### Test Concentrator (helper tool, not part of firmware)

A minimal test concentrator (Rust, lives in `tools/test_concentrator/`) that:
- Listens on a TCP port
- Accepts yamux connections (as server)
- On receiving a ping frame: validates via `network_transport::Frame::decode()`, swaps msg_type to pong, echoes payload, sends back
- Optionally: sends frames with bad CRC to test rejection
- Optionally: introduces artificial latency to test timeout/reconnect logic
- Uses the same `network_transport` crate as the node (shared dependency — guarantees wire compatibility)

---

## 9. ESP32-S3-BOX-3 Specific Configuration

### sdkconfig.defaults.esp32s3

Key settings:

```
# Flash
CONFIG_ESPTOOLPY_FLASHSIZE_16MB=y
CONFIG_ESPTOOLPY_FLASHMODE_QIO=y
CONFIG_ESPTOOLPY_FLASHFREQ_80M=y

# PSRAM (Octal)
CONFIG_SPIRAM=y
CONFIG_SPIRAM_MODE_OCT=y
CONFIG_SPIRAM_SPEED_80M=y

# LVGL memory — use PSRAM for frame buffers
CONFIG_LV_USE_MALLOC=2
CONFIG_LV_MEM_CUSTOM=y

# Display
CONFIG_LV_HOR_RES_MAX=320
CONFIG_LV_VER_RES_MAX=240
CONFIG_LV_COLOR_DEPTH_16=y
```

### BSP Integration

The `espressif/esp-box-3` BSP component handles:
- SPI bus init for the ILI9341 display (GPIO pins, clock, CS)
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

## 10. Open Questions / Decisions to Confirm

1. **`network_transport` crate location**: Is it a path dependency (`../../network_transport`), a git dependency, or published to a registry? The `Cargo.toml` needs the exact source.
2. **`yamux` crate async vs sync**: The `yamux` crate (libp2p) is async (`futures`-based). On ESP32 with `std` via `esp-idf-sys`, we need either: (a) a lightweight async runtime (e.g., `smol` or `embassy` with std compat), (b) a synchronous yamux implementation, or (c) manually driving futures with `block_on`. Option (c) is simplest for a single-connection node — use `futures::executor::block_on` in the Rust node task. Decide before Phase 5.
3. **WiFi credentials**: Hardcoded in `node_config.h` for now, or use `menuconfig` / NVS provisioning?
4. **Concentrator address**: Hardcoded IP:port, mDNS discovery, or configurable via BLE provisioning?
5. **Yamux role**: This plan assumes the ESP32 is the yamux **client** (dialer). Confirm the concentrator is the yamux server.
6. **LVGL version**: v8.3 (stable, widely used with ESP-IDF BSPs) vs v9.x (newer API, may not be fully supported by the BOX-3 BSP yet). Recommend v8.3 unless the BSP has migrated.
7. **Touch input**: The BOX-3 has a capacitive touchscreen. This plan initializes it via BSP but doesn't define touch interactions beyond future use. Should we add touch controls (e.g., tap to force ping, swipe to scroll logs)?
8. **`esp-idf-sys` build integration**: The `esp-idf-sys` crate can either bind to an externally-built ESP-IDF (our case, since `idf.py` drives the build) or build ESP-IDF itself. We need the "bindings-only" mode where `esp-idf-sys` generates Rust bindings for the ESP-IDF headers but does not re-build the framework. Confirm this works with the CMake component approach.
