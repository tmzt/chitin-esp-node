#include "display_ui.h"

#include <cstdio>
#include <cstring>
#include <inttypes.h>
#include "esp_log.h"

#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-enum-enum-conversion"
#include "bsp/esp-bsp.h"
#include "lvgl.h"
#pragma GCC diagnostic pop

static const char *TAG = "display-ui";

// ── Widget handles ─────────────────────────────────────────────────────
static lv_obj_t *lbl_status = nullptr;   // top line: WiFi + connection
static lv_obj_t *lbl_rtt = nullptr;      // RTT line
static lv_obj_t *ta_log = nullptr;       // scrolling log

// ── Uptime ─────────────────────────────────────────────────────────────
static uint32_t uptime_seconds = 0;

static void uptime_timer_cb(lv_timer_t *)
{
    uptime_seconds++;
}

// ── UI Init ────────────────────────────────────────────────────────────

void ui_init(void)
{
    bsp_display_start();
    bsp_display_backlight_on();
    ESP_LOGI(TAG, "BSP display initialized");

    bsp_display_lock(0);

    lv_obj_t *scr = lv_scr_act();
    lv_obj_set_style_bg_color(scr, lv_color_black(), 0);
    lv_obj_set_style_pad_all(scr, 4, 0);

    // ── Status line (top) ──────────────────────────────────────────────
    lbl_status = lv_label_create(scr);
    lv_label_set_text(lbl_status, "WiFi: --");
    lv_obj_align(lbl_status, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_set_width(lbl_status, 312);
    lv_label_set_long_mode(lbl_status, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(lbl_status, lv_color_make(0x40, 0xFF, 0x40), 0);
    lv_obj_set_style_text_font(lbl_status, &lv_font_montserrat_20, 0);

    // ── RTT line ───────────────────────────────────────────────────────
    lbl_rtt = lv_label_create(scr);
    lv_label_set_text(lbl_rtt, "");
    lv_obj_align(lbl_rtt, LV_ALIGN_TOP_LEFT, 0, 28);
    lv_obj_set_width(lbl_rtt, 312);
    lv_obj_set_style_text_color(lbl_rtt, lv_color_make(0x80, 0xC0, 0xFF), 0);
    lv_obj_set_style_text_font(lbl_rtt, &lv_font_montserrat_18, 0);

    // ── Log area (rest of screen) ──────────────────────────────────────
    ta_log = lv_textarea_create(scr);
    lv_obj_set_size(ta_log, 312, 176);  // 240 - 28 - 24 - margins
    lv_obj_align(ta_log, LV_ALIGN_TOP_LEFT, 0, 56);
    lv_textarea_set_text(ta_log, "");
    lv_obj_set_style_bg_color(ta_log, lv_color_make(0x08, 0x08, 0x10), 0);
    lv_obj_set_style_text_color(ta_log, lv_color_make(0xA0, 0xA0, 0xA0), 0);
    lv_obj_set_style_text_font(ta_log, &lv_font_montserrat_14, 0);
    lv_obj_set_style_border_width(ta_log, 1, 0);
    lv_obj_set_style_border_color(ta_log, lv_color_make(0x30, 0x30, 0x40), 0);
    lv_obj_set_style_pad_all(ta_log, 4, 0);
    lv_textarea_set_cursor_click_pos(ta_log, false);
    lv_obj_clear_flag(ta_log, LV_OBJ_FLAG_CLICK_FOCUSABLE);

    // Uptime timer
    lv_timer_create(uptime_timer_cb, 1000, nullptr);

    bsp_display_unlock();
    ESP_LOGI(TAG, "UI ready (320x240)");
}

// ── Status updates ─────────────────────────────────────────────────────

static char wifi_str[24] = "WiFi: --";
static char conn_str[32] = "";

static void refresh_status()
{
    char buf[64];
    if (conn_str[0]) {
        snprintf(buf, sizeof(buf), "%s | %s", wifi_str, conn_str);
    } else {
        snprintf(buf, sizeof(buf), "%s", wifi_str);
    }
    lv_label_set_text(lbl_status, buf);
}

void ui_set_wifi_status(const char *status)
{
    bsp_display_lock(0);
    snprintf(wifi_str, sizeof(wifi_str), "WiFi: %.16s", status);
    refresh_status();
    bsp_display_unlock();
}

void ui_set_connection_status(const char *status)
{
    bsp_display_lock(0);
    snprintf(conn_str, sizeof(conn_str), "%.24s", status);
    refresh_status();

    // Color-code
    if (strcmp(status, "Connected") == 0) {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0x40, 0xFF, 0x40), 0);
    } else if (strstr(status, "Reconnect") || strstr(status, "Connect")) {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0xFF, 0xFF, 0x00), 0);
    } else {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0xFF, 0x80, 0x00), 0);
    }
    bsp_display_unlock();
}

void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)
{
    bsp_display_lock(0);
    char buf[48];
    snprintf(buf, sizeof(buf), "RTT %" PRIu32 "ms  avg %" PRIu32 "ms  #%" PRIu32,
             rtt_ms, avg_ms, seq);
    lv_label_set_text(lbl_rtt, buf);
    bsp_display_unlock();
}

void ui_log(const char *line)
{
    bsp_display_lock(0);

    lv_textarea_add_text(ta_log, line);
    lv_textarea_add_text(ta_log, "\n");

    // Trim to last ~400 chars
    const char *text = lv_textarea_get_text(ta_log);
    if (text && strlen(text) > 500) {
        const char *trim = text + strlen(text) - 400;
        const char *nl = strchr(trim, '\n');
        if (nl) {
            lv_textarea_set_text(ta_log, nl + 1);
        }
    }

    lv_textarea_set_cursor_pos(ta_log, LV_TEXTAREA_CURSOR_LAST);
    bsp_display_unlock();

    ESP_LOGI("node", "%s", line);
}
