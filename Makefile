# chitin-esp-node Makefile
# Wraps idf.py. Device selection (BOARD) is independent of flashing (PORT/BAUD).

# --- Device selection --------------------------------------------------------
# BOARD selects the physical device; the chip target (esp32s3 / esp32) is
# derived from it. Add new entries here + a matching sdkconfig.defaults.<BOARD>.
BOARD ?= esp32s3-box3
# Exported so main/CMakeLists.txt can derive CHITIN_BOARD_* compile defines
# from $ENV{BOARD} — per-board C feature switches.
export BOARD

ifeq ($(BOARD),esp32s3-box3)
  TARGET := esp32s3
else ifeq ($(BOARD),wt01-nonplus)
  TARGET := esp32
else
  $(error Unknown BOARD '$(BOARD)'. Known: esp32s3-box3, wt01-nonplus)
endif

# Per-device Kconfig defaults: shared file + device-specific file.
# ESP-IDF reads this env var and chains the files.
SDKCONFIG_DEFAULTS := sdkconfig.defaults;sdkconfig.defaults.$(BOARD)
export SDKCONFIG_DEFAULTS

# --- Flashing ----------------------------------------------------------------
PORT         ?= $(firstword $(wildcard /dev/tty.usbmodem* /dev/ttyACM0 /dev/ttyUSB0))
BAUD         ?= 460800
BUILD_DIR    := build
MONITOR_BAUD ?= 115200

# Source ESP-IDF environment via idf.sh (sets IDF_PATH, PATH, venv)
# idf.sh defines idf.py as an alias (not expanded in non-interactive make shells),
# so we call it via python after sourcing.
IDF_EXPORT := . $(CURDIR)/idf.sh;
IDF_PY     := python $$IDF_PATH/tools/idf.py

# --- Primary Targets ---------------------------------------------------------

.PHONY: all build merge flash flash-full monitor clean fullclean menuconfig size \
        set-target erase flash-monitor test-concentrator help FORCE

# Apple's GNU Make 3.81 (on macOS) can short-circuit a .PHONY target when a
# same-named directory exists (our `build/` dir matches the `build` target).
# Adding FORCE — an always-out-of-date sentinel — as a prereq dodges that.
FORCE:

# Single-image artifact (bootloader + partition table + app combined,
# flashed at offset 0x0). Per-BOARD so different devices don't overwrite.
# Absolute path because idf.py merge-bin cd's into build/ before running.
FULL_IMG := $(abspath $(BUILD_DIR))/chitin-esp-node-$(BOARD)-full.bin

## Default: build the firmware image (incl. merged -full image)
all: build

## Set the chip target for the current BOARD (run once after clone or fullclean)
set-target: FORCE
	$(IDF_EXPORT) $(IDF_PY) set-target $(TARGET)

## Build the firmware image (ELF + per-partition binaries + merged -full image)
##   Triggers: CMake configure -> cbindgen -> cargo build -> C++ compile -> link -> bin -> merge
##   Outputs: build/chitin-esp-node.bin, build/bootloader/bootloader.bin,
##            build/partition_table/partition-table.bin,
##            build/chitin-esp-node-$(BOARD)-full.bin (single image, flash at 0x0)
build: FORCE
	$(IDF_EXPORT) $(IDF_PY) build
	$(IDF_EXPORT) $(IDF_PY) merge-bin -f raw -t 0x0 -o $(FULL_IMG)

## Only run the merge step (assumes `build` already ran)
merge: FORCE
	$(IDF_EXPORT) $(IDF_PY) merge-bin -f raw -t 0x0 -o $(FULL_IMG)

## Flash the firmware to the connected device (PORT is independent of BOARD)
flash:
	$(IDF_EXPORT) $(IDF_PY) -p $(PORT) -b $(BAUD) flash

## Flash the merged -full image at offset 0x0 (single esptool write-flash call).
flash-full:
	$(IDF_EXPORT) python -m esptool --chip $(TARGET) -p $(PORT) -b $(BAUD) \
	    --before default-reset --after hard-reset write-flash 0x0 $(FULL_IMG)

## Open the serial monitor (Ctrl-] to exit)
monitor:
	$(IDF_EXPORT) $(IDF_PY) -p $(PORT) -b $(MONITOR_BAUD) monitor

## Flash and immediately open the serial monitor
flash-monitor:
	$(IDF_EXPORT) $(IDF_PY) -p $(PORT) -b $(BAUD) flash monitor

## Erase entire flash (use before first flash or to reset NVS)
erase:
	$(IDF_EXPORT) $(IDF_PY) -p $(PORT) erase-flash

# --- Build Variants -----------------------------------------------------------

## Clean build artifacts (keeps sdkconfig)
clean:
	$(IDF_EXPORT) $(IDF_PY) clean

## Full clean: remove build dir, sdkconfig, and managed_components
##   Requires re-running `make set-target` afterwards
fullclean:
	$(IDF_EXPORT) $(IDF_PY) fullclean
	rm -rf managed_components

## Open interactive Kconfig menu (WiFi creds, log level, etc.)
menuconfig:
	$(IDF_EXPORT) $(IDF_PY) menuconfig

## Print firmware size breakdown (text, data, bss per component)
size:
	$(IDF_EXPORT) $(IDF_PY) size

## Print detailed size info per component
size-components:
	$(IDF_EXPORT) $(IDF_PY) size-components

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
	@echo "  Device selection (independent of PORT):"
	@echo "    BOARD=esp32s3-box3     (default) ESP32-S3-BOX-3"
	@echo "    BOARD=wt01-nonplus     WT01-SC01 v3.2 (ESP-WROOM-32)"
	@echo ""
	@echo "  Setup (run once per BOARD):"
	@echo "    make BOARD=<name> set-target"
	@echo ""
	@echo "  Build & Flash:"
	@echo "    make BOARD=<name> build        Build firmware image (incl. merged -full image)"
	@echo "    make merge                     Re-run merge step only (requires prior build)"
	@echo "    make flash                     Flash per-partition binaries (PORT=$(PORT))"
	@echo "    make flash-full                Flash the merged -full image at 0x0"
	@echo "    make flash-monitor             Flash + open serial monitor"
	@echo "    make monitor                   Open serial monitor only"
	@echo "    make erase                     Erase entire flash"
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
	@echo "    BOARD=$(BOARD) (TARGET=$(TARGET))"
	@echo "    PORT=$(PORT)"
	@echo "    BAUD=$(BAUD)"
