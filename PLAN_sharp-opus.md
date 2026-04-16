# Implementation Plan: Add Detailed README (sharp-opus)

## 1. Project Overview

Create a comprehensive `README.md` for the `chitin-esp-node` project. The project is an ESP32 firmware node built with ESP-IDF that connects to a concentrator over TCP, multiplexes the connection using the yamux protocol, exchanges fixed 16-byte frames, and implements a ping/pong heartbeat mechanism. The application layer is written in C++ and the yamux/framing core is written in Rust.

The README should serve as the primary entry point for anyone encountering the repository -- providing enough context to understand what the project does, how it is structured, how to build and flash it, and how to test it.

---

## 2. Architecture

This is a documentation-only task. No code, firmware, or build system changes are involved. The sole deliverable is a single `README.md` file in the project root.

### Information Sources

The README content should be derived from:

- `PLAN_sharp-apex.md` -- contains the full architecture, file structure, dependencies, frame format, and test criteria
- `SPEC_sharp-apex.md` / `SPEC_bright-mesa.md` -- the project's one-line description
- Existing source files (once implemented) for accurate API references and examples
- ESP-IDF and esp-rs documentation for prerequisite/toolchain instructions

---

## 3. File / Directory Structure

Only one file is created:

```
chitin-esp-node/
└── README.md        # New file (this plan's deliverable)
```

No other files are added, modified, or deleted.

---

## 4. Dependencies

No new code dependencies. The README itself requires no tooling.

For writing the README accurately, the author needs access to:

- The existing `PLAN_sharp-apex.md` (architecture, frame format, directory layout)
- Knowledge of ESP-IDF v5.x build workflow (`idf.py`)
- Knowledge of Rust cross-compilation for ESP32 (`xtensa-esp32-none-elf` or `esp-rs` toolchain)
- Knowledge of the yamux protocol basics

---

## 5. Step-by-Step Implementation

### Step 1: Create README.md with the following sections

#### Section 1 -- Title and Badges
- Project name: `chitin-esp-node`
- One-line description: ESP32 node firmware with TCP+yamux multiplexing, 16-byte frame protocol, and ping/pong heartbeat
- Optional badges: ESP-IDF version, Rust toolchain, license

#### Section 2 -- Overview
- What the project is (ESP32 firmware node)
- What it does (connects to a concentrator over TCP, multiplexes via yamux, exchanges 16-byte fixed frames, ping/pong heartbeat)
- Role in the larger system (acts as a yamux client; the concentrator is the yamux server)
- Language split: C++ application layer, Rust core (yamux + frame codec), C FFI bridge

#### Section 3 -- Architecture Diagram
- Reproduce the ASCII architecture diagram from `PLAN_sharp-apex.md` showing the layer stack:
  - App Layer (C++) -> Yamux Session (Rust) -> Frame Codec (Rust) -> TCP/IP (lwIP) -> WiFi -> Concentrator
- Include the layer responsibilities table (Layer, Language, Role)

#### Section 4 -- Frame Format
- Reproduce the 16-byte frame format table from `PLAN_sharp-apex.md`:
  - version (1 byte), msg_type (1 byte), stream_id (2 bytes, big-endian u16), sequence (4 bytes, big-endian u32), payload (4 bytes), checksum (4 bytes, CRC-32 over bytes 0..11)
- Note that frames are fixed-size with no length prefix

#### Section 5 -- Directory Structure
- Reproduce the directory tree from `PLAN_sharp-apex.md`
- Brief annotation of each file/directory's purpose

#### Section 6 -- Prerequisites
- Hardware: ESP32 dev board (ESP32-WROOM-32 or similar)
- ESP-IDF v5.1+ installed and sourced (`$IDF_PATH` set, `. $IDF_PATH/export.sh`)
- Rust toolchain with ESP32 target support:
  - `rustup` installed
  - ESP32 Rust target (`xtensa-esp32-none-elf` or via `espup`)
  - `cbindgen` installed (`cargo install cbindgen`)
- A USB cable and serial driver for flashing
- A network the ESP32 can join (WiFi STA mode)

#### Section 7 -- Configuration
- Explain `main/node_config.h`: WiFi SSID/password, concentrator IP/port, ping interval, pong timeout
- Mention `sdkconfig.defaults` for ESP-IDF Kconfig values
- Mention `idf.py menuconfig` as an alternative for runtime config

#### Section 8 -- Building
- Step-by-step commands:
  1. Clone the repo
  2. Source ESP-IDF environment: `. $IDF_PATH/export.sh`
  3. Set target: `idf.py set-target esp32`
  4. Build: `idf.py build`
- Note that the build system invokes `cargo build` automatically for the Rust component via the CMake integration in `components/chitin_core/CMakeLists.txt`

#### Section 9 -- Flashing and Monitoring
- Flash: `idf.py -p /dev/ttyUSB0 flash`
- Monitor serial output: `idf.py -p /dev/ttyUSB0 monitor`
- Combined: `idf.py -p /dev/ttyUSB0 flash monitor`
- Expected serial output on successful boot: WiFi connected log, TCP connected log, yamux session established, ping/pong exchange logs

#### Section 10 -- Testing
- **Rust unit tests (host)**: `cd components/chitin_core && cargo test`
  - Frame encode/decode round-trip
  - Checksum validation (corrupted frames rejected)
  - Yamux stream open/close
- **Integration tests (on-device)**:
  - Requires the test concentrator running on the network
  - Describe how to start the test concentrator: `cd tools/ && python concentrator.py` (or `cargo run` if Rust-based)
  - What to verify: ping/pong cycles in serial log, reconnection after concentrator restart
- **Build verification**: zero warnings, flash size fits 4MB, free heap > 100KB after init

#### Section 11 -- Test Concentrator
- Location: `tools/` directory
- Purpose: minimal TCP server that speaks yamux, echoes pings as pongs
- How to run it
- Options: can send bad-CRC frames to test rejection

#### Section 12 -- Protocol Details
- Yamux: link to the yamux spec (hashicorp/yamux)
- Ping/pong flow:
  1. Node opens a yamux stream
  2. Every N seconds, sends a ping frame (msg_type=0x01, incrementing sequence)
  3. Concentrator responds with pong frame (msg_type=0x02, same sequence)
  4. Node logs round-trip time
  5. If no pong within timeout, node triggers reconnect

#### Section 13 -- Troubleshooting
- Common issues:
  - WiFi not connecting: check SSID/password in `node_config.h`, ensure network is 2.4GHz
  - TCP connection refused: check concentrator IP/port, firewall rules
  - Build fails on Rust component: ensure ESP32 Rust target is installed, check `$IDF_PATH`
  - CRC mismatch warnings: expected if testing with bad-CRC tool; otherwise indicates transport corruption

#### Section 14 -- License
- Placeholder for license (TBD or as specified by the project)

### Step 2: Review and validate

- Re-read the completed README against `PLAN_sharp-apex.md` to ensure all technical details are accurate
- Verify all file paths referenced in the README match the planned directory structure
- Ensure commands are correct for ESP-IDF v5.x
- Check that no section references unimplemented features without noting they are planned

---

## 6. Verification / Test Criteria

Since this is a documentation-only deliverable, verification is qualitative:

| Criterion | How to Verify |
|-----------|---------------|
| **File exists** | `README.md` is present in the project root |
| **Completeness** | README covers all sections listed in Step 1 (overview, architecture, frame format, directory structure, prerequisites, configuration, building, flashing, testing, test concentrator, protocol details, troubleshooting, license) |
| **Accuracy** | All technical details (frame format, byte offsets, sizes, field names, CRC range, yamux role, commands) match `PLAN_sharp-apex.md` |
| **Build commands correct** | `idf.py build`, `idf.py flash`, `cargo test` commands are syntactically correct for ESP-IDF v5.x |
| **No broken references** | All file paths mentioned in the README correspond to files in the planned directory structure |
| **Renders correctly** | README renders properly as GitHub-flavored Markdown (tables, code blocks, headers, ASCII diagrams) |
| **Self-contained** | A developer unfamiliar with the project can understand what it does, set up prerequisites, build, flash, and test by following the README alone |
| **No implementation** | This plan produces only `README.md` -- no code, build, or config files are created or modified |
