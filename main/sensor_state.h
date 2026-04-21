// Shared sensor readings, written by a background task and read without
// locking by UI / telemetry code. Values are board-specific; functions
// return sentinel values (0 or NaN) when the sensor isn't wired on this
// build.

#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// ── Battery (ESP32-S3-BOX-3 + ESP32-S3-BOX-3-SENSOR only) ──────────────
// VBAT in millivolts, as measured after the 301k/100k divider on the
// SENSOR accessory and calibrated via the ESP32-S3 curve-fitting ADC
// calibration. 0 = not yet measured / no sensor present.
uint32_t sensor_vbat_mv(void);

// State of charge in percent (0.0 – 100.0). NaN = unknown.
// Derived from vbat_mv via a coarse Li-Ion discharge curve.
float    sensor_soc_pct(void);

// Bit flags for side-channel state (none of it can be read from the MCU
// on the SENSOR — the charger's CHRG/STDBY lines only drive the LEDs —
// so this is derived heuristically from VBAT trend over a window).
#define SENSOR_FLAG_BATTERY_PRESENT  (1u << 0) // a plausible VBAT seen
#define SENSOR_FLAG_CHARGING         (1u << 1) // VBAT rising
uint32_t sensor_flags(void);

#ifdef __cplusplus
} // extern "C"
#endif
