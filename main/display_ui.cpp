#include "display_ui.h"

#include <cstdio>
#include <cstring>
#include <inttypes.h>
#include "esp_log.h"

// Suppress LVGL v9 enum deprecation warnings (in their headers, not our code)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-enum-enum-conversion"
#include "bsp/esp-bsp.h"
#include "lvgl.h"
#pragma GCC diagnostic pop

static const char *TAG = "display-ui";

// LVGL widget handles
static lv_obj_t *lbl_wifi_status = nullptr;
static lv_obj_t *lbl_conn_status = nullptr;
static lv_obj_t *lbl_uptime = nullptr;
static lv_obj_t *lbl_rtt_value = nullptr;
static lv_obj_t *lbl_rtt_avg = nullptr;
static lv_obj_t *lbl_rtt_seq = nullptr;
static lv_obj_t *bar_rtt = nullptr;
static lv_obj_t *ta_log = nullptr;

// RTT tracking state removed — Rust now passes the authoritative
// rolling average and sequence number via the callback parameters.

// Uptime counter
static uint32_t uptime_seconds = 0;

static void uptime_timer_cb(lv_timer_t *timer)
{
    (void)timer;
    uptime_seconds++;
    uint32_t mins = uptime_seconds / 60;
    uint32_t secs = uptime_seconds % 60;
    char buf[32];
    snprintf(buf, sizeof(buf), "Up: %" PRIu32 "m%02" PRIu32 "s", mins, secs);
    lv_label_set_text(lbl_uptime, buf);
}

void ui_init(void)
{
    // Initialize BSP display (ILI9341, SPI, backlight, LVGL tick)
    bsp_display_start();
    bsp_display_backlight_on();

    ESP_LOGI(TAG, "BSP display initialized");

    // Lock LVGL mutex for UI creation
    bsp_display_lock(0);

    // Get the active screen
    lv_obj_t *scr = lv_scr_act();
    lv_obj_set_style_bg_color(scr, lv_color_black(), 0);

    // === Status bar (top 24px) ===
    lv_obj_t *status_bar = lv_obj_create(scr);
    lv_obj_set_size(status_bar, 320, 24);
    lv_obj_align(status_bar, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_set_style_bg_color(status_bar, lv_color_make(0x20, 0x20, 0x30), 0);
    lv_obj_set_style_pad_all(status_bar, 2, 0);
    lv_obj_set_style_border_width(status_bar, 0, 0);
    lv_obj_clear_flag(status_bar, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_flex_flow(status_bar, LV_FLEX_FLOW_ROW);
    lv_obj_set_flex_align(status_bar, LV_FLEX_ALIGN_SPACE_BETWEEN,
                          LV_FLEX_ALIGN_CENTER, LV_FLEX_ALIGN_CENTER);

    lbl_wifi_status = lv_label_create(status_bar);
    lv_label_set_text(lbl_wifi_status, "WiFi: --");
    lv_obj_set_style_text_color(lbl_wifi_status, lv_color_white(), 0);
    lv_obj_set_style_text_font(lbl_wifi_status, &lv_font_montserrat_14, 0);

    lbl_conn_status = lv_label_create(status_bar);
    lv_label_set_text(lbl_conn_status, "TCP: Disconnected");
    lv_obj_set_style_text_color(lbl_conn_status, lv_color_make(0xFF, 0x80, 0x00), 0);
    lv_obj_set_style_text_font(lbl_conn_status, &lv_font_montserrat_14, 0);

    lbl_uptime = lv_label_create(status_bar);
    lv_label_set_text(lbl_uptime, "Up: 0m00s");
    lv_obj_set_style_text_color(lbl_uptime, lv_color_make(0x80, 0x80, 0x80), 0);
    lv_obj_set_style_text_font(lbl_uptime, &lv_font_montserrat_14, 0);

    // === RTT panel (middle, 60px) ===
    lv_obj_t *rtt_panel = lv_obj_create(scr);
    lv_obj_set_size(rtt_panel, 320, 60);
    lv_obj_align(rtt_panel, LV_ALIGN_TOP_LEFT, 0, 24);
    lv_obj_set_style_bg_color(rtt_panel, lv_color_make(0x10, 0x10, 0x20), 0);
    lv_obj_set_style_pad_all(rtt_panel, 4, 0);
    lv_obj_set_style_border_width(rtt_panel, 0, 0);
    lv_obj_clear_flag(rtt_panel, LV_OBJ_FLAG_SCROLLABLE);

    lbl_rtt_value = lv_label_create(rtt_panel);
    lv_label_set_text(lbl_rtt_value, "RTT: -- ms");
    lv_obj_align(lbl_rtt_value, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_set_style_text_color(lbl_rtt_value, lv_color_make(0x00, 0xFF, 0x80), 0);
    lv_obj_set_style_text_font(lbl_rtt_value, &lv_font_montserrat_14, 0);

    lbl_rtt_avg = lv_label_create(rtt_panel);
    lv_label_set_text(lbl_rtt_avg, "Avg: -- ms");
    lv_obj_align(lbl_rtt_avg, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_text_color(lbl_rtt_avg, lv_color_make(0x80, 0xC0, 0xFF), 0);
    lv_obj_set_style_text_font(lbl_rtt_avg, &lv_font_montserrat_14, 0);

    lbl_rtt_seq = lv_label_create(rtt_panel);
    lv_label_set_text(lbl_rtt_seq, "Seq: 0");
    lv_obj_align(lbl_rtt_seq, LV_ALIGN_TOP_RIGHT, 0, 0);
    lv_obj_set_style_text_color(lbl_rtt_seq, lv_color_make(0x80, 0x80, 0x80), 0);
    lv_obj_set_style_text_font(lbl_rtt_seq, &lv_font_montserrat_14, 0);

    // RTT bar (scaled 0-100ms)
    bar_rtt = lv_bar_create(rtt_panel);
    lv_obj_set_size(bar_rtt, 300, 14);
    lv_obj_align(bar_rtt, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_bar_set_range(bar_rtt, 0, 100);
    lv_bar_set_value(bar_rtt, 0, LV_ANIM_OFF);
    lv_obj_set_style_bg_color(bar_rtt, lv_color_make(0x30, 0x30, 0x40), LV_PART_MAIN);
    lv_obj_set_style_bg_color(bar_rtt, lv_color_make(0x00, 0xC0, 0x60), LV_PART_INDICATOR);

    // === Log panel (bottom, remaining space) ===
    ta_log = lv_textarea_create(scr);
    lv_obj_set_size(ta_log, 320, 156); // 240 - 24 - 60 = 156
    lv_obj_align(ta_log, LV_ALIGN_TOP_LEFT, 0, 84);
    lv_textarea_set_text(ta_log, "");
    lv_obj_set_style_bg_color(ta_log, lv_color_black(), 0);
    lv_obj_set_style_text_color(ta_log, lv_color_make(0xC0, 0xC0, 0xC0), 0);
    lv_obj_set_style_text_font(ta_log, &lv_font_montserrat_14, 0);
    lv_obj_set_style_border_width(ta_log, 0, 0);
    lv_textarea_set_cursor_click_pos(ta_log, false);
    lv_obj_clear_flag(ta_log, LV_OBJ_FLAG_CLICK_FOCUSABLE);

    // Uptime timer — fires every 1 second
    lv_timer_create(uptime_timer_cb, 1000, nullptr);

    bsp_display_unlock();

    ESP_LOGI(TAG, "UI layout created");
}

void ui_set_wifi_status(const char *status)
{
    bsp_display_lock(0);
    char buf[32];
    snprintf(buf, sizeof(buf), "WiFi: %s", status);
    lv_label_set_text(lbl_wifi_status, buf);
    bsp_display_unlock();
}

void ui_set_connection_status(const char *status)
{
    bsp_display_lock(0);
    char buf[32];
    snprintf(buf, sizeof(buf), "TCP: %s", status);
    lv_label_set_text(lbl_conn_status, buf);

    // Color-code connection status
    if (strcmp(status, "Connected") == 0) {
        lv_obj_set_style_text_color(lbl_conn_status, lv_color_make(0x00, 0xFF, 0x00), 0);
    } else if (strstr(status, "Reconnecting") != nullptr || strcmp(status, "Connecting...") == 0) {
        lv_obj_set_style_text_color(lbl_conn_status, lv_color_make(0xFF, 0xFF, 0x00), 0);
    } else {
        lv_obj_set_style_text_color(lbl_conn_status, lv_color_make(0xFF, 0x80, 0x00), 0);
    }

    bsp_display_unlock();
}

void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)
{
    bsp_display_lock(0);

    char buf[24];
    snprintf(buf, sizeof(buf), "RTT: %u ms", (unsigned)rtt_ms);
    lv_label_set_text(lbl_rtt_value, buf);

    snprintf(buf, sizeof(buf), "Avg: %u ms", (unsigned)avg_ms);
    lv_label_set_text(lbl_rtt_avg, buf);

    snprintf(buf, sizeof(buf), "Seq: %05u", (unsigned)seq);
    lv_label_set_text(lbl_rtt_seq, buf);

    // Clamp RTT to 0-100 for bar display
    uint32_t bar_val = rtt_ms > 100 ? 100 : rtt_ms;
    lv_bar_set_value(bar_rtt, (int32_t)bar_val, LV_ANIM_ON);

    bsp_display_unlock();
}

void ui_log(const char *line)
{
    bsp_display_lock(0);

    // Append line with newline
    lv_textarea_add_text(ta_log, line);
    lv_textarea_add_text(ta_log, "\n");

    // Keep only the last ~8 lines by trimming if text gets too long
    const char *text = lv_textarea_get_text(ta_log);
    if (text && strlen(text) > 600) {
        // Find the position to trim from (keep last 500 chars)
        const char *trim_start = text + strlen(text) - 500;
        // Find the next newline after trim_start for clean line boundary
        const char *newline = strchr(trim_start, '\n');
        if (newline) {
            lv_textarea_set_text(ta_log, newline + 1);
        }
    }

    // Scroll to bottom
    lv_textarea_set_cursor_pos(ta_log, LV_TEXTAREA_CURSOR_LAST);

    bsp_display_unlock();

    // Also log to serial for debugging
    ESP_LOGI("node", "%s", line);
}
