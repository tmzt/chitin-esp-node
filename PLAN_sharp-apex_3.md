# Implementation Plan: chitin-esp-node (sharp-apex v3.3)

## 1. Project Overview

Build an ESP32-S3-BOX-3 firmware node using ESP-IDF that:

- Connects to a concentrator over TCP
- Multiplexes the TCP connection using the yamux protocol
- Exchanges 16-byte frames over yamux streams using the shared `network_transport::Frame` format
- Implements a ping/pong heartbeat mechanism
- Displays connection status, RTT, and diagnostics on the BOX-3's built-in LCD via LVGL
- Uses C++ for the application layer and Rust for the yamux/framing core

The node acts as a yamux **client** — it initiates the TCP connection and opens streams to the concentrator (yamux server).

**Key change from prior plan:** The frame codec is not custom — it reuses the existing `network_transport::Frame` crate from the chitin ecosystem. This ensures wire-level compatibility with the concentrator and any other chitin nodes without duplicating the format definition.

---

## 2. Architecture

```
┌──────────────────────────────────────────────────────────┐
│  ESP32-S3-BOX-3 Node                                     │
│                                                          │
│  ┌────────────┐  ┌───────────┐   ┌──────────────┐       │
│  │ App Layer  │─>│  Yamux    │   │  Display/UI  │       │
│  │  (C++)     │  │  Session  │   │  (C++ LVGL)  │       │
│  │            │  │  (Rust)   │   │              │       │
│  │ ping/pong  │  ├───────────┤   │ status, RTT  │       │
│  │ handler    │  │  Frame    │   │ logs panel   │       │
│  │            │  │  Codec    │   │              │       │
│  │            │  │  (Rust)   │   └──────┬───────┘       │
│  └────────────┘  └─────┬─────┘          │ SPI           │
│                        │                │               │
│                  ┌─────┴─────┐   ┌──────┴───────┐       │
│                  │  TCP/IP   │   │  ILI9341 LCD │       │
│                  │  (lwIP)   │   │  (320×240)   │       │
│                  └─────┬─────┘   └──────────────┘       │
│                        │ WiFi                            │
└────────────────────────┼────────────────────────────────┘
                         │
                   ┌─────┴─────┐
                   │Concentrator│
                   └───────────┘
```

### Layer Responsibilities

| Layer | Language | Role |
|-------|----------|------|
| **App (main)** | C++ | WiFi init, task orchestration, ping/pong logic |
| **Display/UI** | C++ (LVGL) | Status display, RTT graph, log tail on the BOX-3 LCD |
| **Yamux session** | Rust | Stream multiplexing over a single TCP socket |
| **Frame codec** | Rust (`network_transport`) | Encode/decode 16-byte frames — **shared crate, not reimplemented** |
| **TCP transport** | C (ESP-IDF lwIP) | BSD socket connect/read/write |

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

**FFI layer:** The `chitin_core` crate wraps `network_transport::Frame` with thin `extern "C"` functions for the C++ side. These FFI wrappers delegate to the shared crate's encode/decode — they contain no frame logic themselves.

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
│   ├── main.cpp                    # app_main(): WiFi, TCP connect, task spawn
│   ├── wifi_station.h / .cpp       # WiFi STA init helpers
│   ├── tcp_transport.h / .cpp      # TCP socket connect/read/write wrappers
│   ├── ping_pong.h / .cpp          # Ping/pong task: send pings, handle pongs
│   ├── display_ui.h / .cpp         # LVGL UI: status screen, RTT, log tail
│   └── node_config.h               # Compile-time config (IP, port, intervals)
│
├── components/
│   └── chitin_core/                # Rust component (yamux + frame FFI wrapper)
│       ├── CMakeLists.txt          # Builds Rust lib, links into ESP-IDF
│       ├── Cargo.toml              # Depends on network_transport + yamux
│       ├── cbindgen.toml           # Generate C header from Rust
│       ├── include/
│       │   └── chitin_core.h       # Auto-generated C FFI header
│       └── src/
│           ├── lib.rs              # Crate root, re-exports
│           ├── ffi.rs              # #[no_mangle] extern "C" wrappers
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
├── PLAN_sharp-apex_3_3.md          # This file
└── chitin-coder.json
```

**Notable differences from prior plan:**
- **No `frame.rs`** — frame logic lives in the `network_transport` crate, not in this project.
- **Added `display_ui.h/.cpp`** — LVGL-based UI for the BOX-3 display.
- **Added `sdkconfig.defaults.esp32s3`** — ESP32-S3-specific Kconfig (PSRAM, flash mode, SPI).
- **`partitions.csv`** updated for 16MB flash.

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
| `log` | Logging (bridge to ESP-IDF `esp_log`) |

**Removed from prior plan:** `crc32fast` and `heapless` — CRC-32 is handled inside `network_transport`; heapless was speculative.

### Rust–ESP32-S3 Toolchain

- **Target:** `xtensa-esp32s3-none-elf` (no_std) or `xtensa-esp32s3-espidf` (std via esp-idf-sys)
- **Recommended approach**: Build Rust as a `staticlib` with `#![no_std]` and link into ESP-IDF via CMake. The `network_transport` crate must support `no_std` (confirm this; if it requires `std`, use the `esp-idf-sys` std approach instead).
- `cbindgen` for generating C headers from Rust

### Build Tools

- `idf.py` (ESP-IDF build system)
- `cargo` with ESP32-S3 Rust target
- `cbindgen` for C header generation
- `idf_component_manager` for LVGL and BSP dependencies

---

## 6. Step-by-Step Implementation

### Phase 1: Project Scaffold & Build System

1. **Create top-level `CMakeLists.txt`** — standard ESP-IDF project boilerplate. Set `EXTRA_COMPONENT_DIRS` to include `components/`. Target: `esp32s3`.
2. **Create `main/CMakeLists.txt`** — register main component with `idf_component_register(SRCS ... INCLUDE_DIRS ... REQUIRES esp_wifi esp_event nvs_flash lwip esp_lcd esp_timer)`. Add `idf_component.yml` to pull LVGL and BSP from the component registry.
3. **Create `sdkconfig.defaults`** — WiFi STA mode, lwIP socket API, log level.
4. **Create `sdkconfig.defaults.esp32s3`** — enable Octal PSRAM (`CONFIG_SPIRAM=y`, `CONFIG_SPIRAM_MODE_OCT=y`), set flash to QIO 80MHz, 16MB flash size, appropriate partition table.
5. **Create `partitions.csv`** — partition layout for 16MB flash: factory app (4MB), OTA_0 (4MB), NVS (24KB), PHY (4KB), remaining for storage.
6. **Create `components/chitin_core/` scaffold** — `Cargo.toml` with `network_transport` dependency (path or git), `crate-type = ["staticlib"]`, `cbindgen.toml`, `CMakeLists.txt` that invokes `cargo build --target xtensa-esp32s3-none-elf` and links the `.a`.
7. **Verify**: `idf.py set-target esp32s3 && idf.py build` succeeds with an empty `app_main()` and a Rust lib that exports a single trivial FFI function.

### Phase 2: Display & UI Foundation (C++ / LVGL)

8. **Initialize BSP and display** — in `main.cpp`, call `bsp_display_start()` from the ESP-BOX-3 BSP. This sets up the ILI9341 SPI LCD, backlight, and LVGL tick timer. Acquire the LVGL mutex before any UI calls.
9. **Implement `display_ui.cpp`** — create the initial UI layout:
   - **Status bar** (top): WiFi state icon/text, connection state ("Disconnected" / "Connecting" / "Connected"), uptime.
   - **RTT panel** (middle): Last RTT value in ms, rolling average, a simple bar chart or label showing recent RTT history (last 10 values).
   - **Log panel** (bottom): Scrolling text area showing the last ~8 log lines (ping sent, pong received, errors, reconnects).
   - Use LVGL `lv_label`, `lv_textarea`, and `lv_chart` (or `lv_bar`) widgets. Keep it simple — no custom themes.
10. **Expose update functions** — `display_ui.h` provides:
    - `ui_init(void)` — creates the screen layout.
    - `ui_set_wifi_status(const char* status)` — updates WiFi state text.
    - `ui_set_connection_status(const char* status)` — updates TCP/yamux state.
    - `ui_update_rtt(uint32_t rtt_ms)` — updates RTT display and chart.
    - `ui_log(const char* line)` — appends a line to the log panel.
    - All functions are thread-safe: they acquire the LVGL mutex internally (or post to the LVGL task via a queue).
11. **Wire LVGL task** — a dedicated FreeRTOS task calls `lv_timer_handler()` every 5–10ms. Pin to core 0 (networking tasks on core 1) to avoid contention.
12. **Verify**: Device boots, display shows the status screen with "Disconnected" state. Touch input registers (for future use).

### Phase 3: WiFi & TCP Transport (C++)

13. **Implement `wifi_station.cpp`** — initialize NVS, `esp_netif`, `esp_event_loop`, configure WiFi STA with SSID/password from `node_config.h`, connect, wait for IP via event group bits. Call `ui_set_wifi_status()` on state changes.
14. **Implement `tcp_transport.cpp`** — `tcp_connect(ip, port)` returns a socket fd. `tcp_send(fd, buf, len)` and `tcp_recv(fd, buf, len)` wrappers with error handling and retry. Call `ui_set_connection_status()` on connect/disconnect.
15. **Wire into `main.cpp`** — `app_main()` calls BSP init, `ui_init()`, WiFi init, then TCP connect. Display updates at each stage.
16. **Verify**: Node boots, display shows WiFi connecting → connected → IP obtained. TCP connects to a test server (`nc -l 5555`), display shows "Connected".

### Phase 4: Frame FFI Wrappers (Rust)

17. **Implement `ffi.rs`** — thin `extern "C"` wrappers that delegate to `network_transport::Frame`:
    - `chitin_frame_encode(msg_type: u8, stream_id: u16, sequence: u32, payload: u32, out_buf: *mut u8) -> i32` — constructs a `Frame` via `network_transport`, calls its `encode()`, copies 16 bytes to `out_buf`. Returns 0 on success.
    - `chitin_frame_decode(in_buf: *const u8, out_msg_type: *mut u8, out_stream_id: *mut u16, out_sequence: *mut u32, out_payload: *mut u32) -> i32` — calls `network_transport::Frame::decode()`, unpacks fields into out-pointers. Returns 0 on success, negative error code on failure.
    - Constants: `CHITIN_MSG_PING`, `CHITIN_MSG_PONG`, `CHITIN_MSG_DATA` — re-export `network_transport`'s message type constants for C++ use.
18. **Generate `chitin_core.h`** via `cbindgen`.
19. **Verify**: Rust unit tests (`cargo test` on host) that round-trip frames via the FFI layer and confirm results match `network_transport::Frame` directly. These tests validate our FFI wrappers, not the frame codec itself (that's `network_transport`'s responsibility).

### Phase 5: Yamux Session (Rust)

20. **Implement `yamux_session.rs`** — wrap the `yamux` crate's `Connection` type. Provide FFI-friendly init/poll/read/write functions. The Rust side needs I/O callbacks that the C++ side satisfies (pass TCP fd's read/write through function pointers or a trait object behind FFI).
21. **Implement `yamux_stream.rs`** — thin wrapper for opening a stream, writing a frame into it, reading a frame from it.
22. **Expose via `ffi.rs`** — `chitin_yamux_new(read_cb, write_cb) -> *mut Session`, `chitin_yamux_open_stream(session) -> stream_id`, `chitin_yamux_send(session, stream_id, frame_buf, len)`, `chitin_yamux_recv(session, stream_id, frame_buf, len)`, `chitin_yamux_poll(session)`.
23. **Verify**: Host-side integration test — two yamux endpoints in a Rust test, send/receive frames over an in-memory transport.

### Phase 6: Ping/Pong Protocol (C++)

24. **Implement `ping_pong.cpp`** — FreeRTOS task that:
    - Opens a yamux stream (stream 0 or a dedicated control stream).
    - Every N seconds (configurable in `node_config.h`, default 10s), constructs a ping frame (`msg_type=0x01`, incrementing sequence, payload = truncated `esp_timer_get_time() / 1000` as u32), encodes via `chitin_frame_encode`, sends via `chitin_yamux_send`.
    - Listens for pong frames (`msg_type=0x02`) on the same stream. Validates via `chitin_frame_decode` (checksum handled by `network_transport`) and matching sequence.
    - Computes round-trip time: `current_ms - pong_payload`. Logs RTT via `ESP_LOGI`. **Calls `ui_update_rtt(rtt_ms)` to update the display.**
    - Calls `ui_log()` for each ping sent, pong received, and error.
    - If no pong received within timeout (default 5s), logs a warning, calls `ui_set_connection_status("Timeout")`, and triggers reconnect.
25. **Wire into `main.cpp`** — after TCP connect, create yamux session, spawn ping/pong task.
26. **Verify**: Run against the test concentrator. Confirm ping/pong exchange, RTT displayed on LCD, log lines scrolling.

### Phase 7: Reconnection & Robustness

27. **TCP reconnect logic** — if socket errors or yamux session fails, tear down, wait with exponential backoff, reconnect. Update display status through each phase ("Reconnecting...", "Backoff 5s", "Connected").
28. **Watchdog** — enable ESP-IDF task watchdog on the ping/pong task; if it blocks too long, system resets.
29. **Display resilience** — LVGL task must not block on network events. All UI updates go through a queue or direct calls protected by the LVGL mutex. If the display task stalls, it should not affect networking (and vice versa, since they are on separate cores).
30. **Verify**: Kill the test concentrator mid-session, confirm the node detects failure (display shows "Disconnected"), reconnects when the concentrator comes back (display shows "Connected"), and resumes ping/pong with RTT updates.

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
| WiFi status | `lv_label` | On WiFi event |
| TCP/yamux status | `lv_label` | On connect/disconnect |
| Uptime | `lv_label` | Every 1s (via LVGL timer) |
| RTT value | `lv_label` | On each pong received |
| RTT average | `lv_label` | On each pong received (rolling 10) |
| Sequence counter | `lv_label` | On each ping sent |
| RTT bar | `lv_bar` | On each pong received (scaled 0–100ms) |
| Log area | `lv_textarea` (read-only) | On each event |

### Threading Model

- **Core 0**: LVGL task (`lv_timer_handler()` loop, 5ms period), touch input polling.
- **Core 1**: Networking tasks (WiFi event handler, TCP transport, ping/pong task).
- **Synchronization**: UI update functions acquire the BSP-provided LVGL mutex. Alternatively, use a FreeRTOS queue: networking tasks post `ui_event_t` structs, the LVGL task drains the queue each tick.

---

## 8. Verification & Test Criteria

### Unit Tests (Rust, run on host)

| Test | Criteria |
|------|----------|
| FFI encode round-trip | `chitin_frame_decode(chitin_frame_encode(...))` recovers original fields |
| FFI matches direct usage | FFI encode output == `network_transport::Frame::new(...).encode()` byte-for-byte |
| FFI error propagation | Corrupted buffer → `chitin_frame_decode` returns negative error code |
| FFI constants match | `CHITIN_MSG_PING` etc. match `network_transport::MsgType::Ping` numeric values |
| Yamux stream open/close | Open 3 streams, send a frame on each, receive correctly, close without error |
| Yamux backpressure | Sending faster than consumer reads does not panic or corrupt data |

### Integration Tests (on-device)

| Test | Criteria |
|------|----------|
| WiFi connect | Node obtains IP within 10s of boot; display shows "Connected" |
| TCP connect | Node connects to concentrator; display updates |
| Yamux handshake | Yamux session established (no protocol errors in logs) |
| Ping/pong exchange | At least 5 consecutive ping/pong cycles with matching sequence numbers; RTT displayed on LCD |
| Round-trip timing | RTT < 500ms on local network, displayed on screen |
| Reconnect on disconnect | After concentrator drops: display shows "Disconnected" → "Reconnecting" → "Connected"; ping/pong resumes |
| Checksum rejection | Concentrator sends frame with bad CRC; node logs warning (via display log panel) and discards |
| Display stability | LVGL rendering stable for 1 hour, no visual glitches, no LVGL mutex deadlocks |
| Long-running stability | 1 hour continuous ping/pong; free heap stable ±5%; no display memory leaks |

### Build Verification

| Check | Criteria |
|-------|----------|
| `idf.py build` | Compiles with zero warnings (`-Werror` for C++, `#![deny(warnings)]` for Rust) |
| `cargo test` (host) | All Rust unit tests pass |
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
2. **`network_transport` no_std support**: Does the crate support `#![no_std]`? If not, we must use the `esp-idf-sys` std approach for the Rust build (target `xtensa-esp32s3-espidf` instead of `xtensa-esp32s3-none-elf`).
3. **Rust `std` vs `no_std`**: The `yamux` crate from libp2p requires `std`. Combined with question 2, this may push us toward the `std` approach via `esp-idf-sys`. Decide before Phase 1.
4. **WiFi credentials**: Hardcoded in `node_config.h` for now, or use `menuconfig` / NVS provisioning?
5. **Concentrator address**: Hardcoded IP:port, mDNS discovery, or configurable via BLE provisioning?
6. **Yamux role**: This plan assumes the ESP32 is the yamux **client** (dialer). Confirm the concentrator is the yamux server.
7. **LVGL version**: v8.3 (stable, widely used with ESP-IDF BSPs) vs v9.x (newer API, may not be fully supported by the BOX-3 BSP yet). Recommend v8.3 unless the BSP has migrated.
8. **Touch input**: The BOX-3 has a capacitive touchscreen. This plan initializes it via BSP but doesn't define touch interactions beyond future use. Should we add touch controls (e.g., tap to force ping, swipe to scroll logs)?
