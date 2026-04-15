#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Initialize the BSP display and create the LVGL UI layout.
 * Must be called from app_main before any other UI functions.
 */
void ui_init(void);

/**
 * Update the WiFi status label.
 * Thread-safe: acquires the LVGL mutex internally.
 */
void ui_set_wifi_status(const char *status);

/**
 * Update the TCP/yamux connection status label.
 * Thread-safe: acquires the LVGL mutex internally.
 */
void ui_set_connection_status(const char *status);

/**
 * Update the RTT display with a new measurement.
 * Rust passes the authoritative rolling average and sequence number.
 * Thread-safe: acquires the LVGL mutex internally.
 */
void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq);

/**
 * Append a log line to the scrolling log panel.
 * Thread-safe: acquires the LVGL mutex internally.
 */
void ui_log(const char *line);

#ifdef __cplusplus
}
#endif
