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

static const char *TAG = "ui";

// ── Widget handles ─────────────────────────────────────────────────────
static lv_obj_t *lbl_status = nullptr;    // top: WiFi + connection
static lv_obj_t *bar_rms = nullptr;       // RMS level bar
static lv_obj_t *lbl_rms = nullptr;       // RMS numeric
static lv_obj_t *lbl_listening = nullptr; // "● LISTENING" / "○ IDLE"
static lv_obj_t *lbl_result = nullptr;    // thinker result (large area)
static lv_obj_t *ta_log = nullptr;        // small log at bottom

// ── Status strings ─────────────────────────────────────────────────────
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

// ── Init ───────────────────────────────────────────────────────────────

void ui_init(void)
{
    bsp_display_start();
    bsp_display_backlight_on();
    bsp_display_lock(0);

    lv_obj_t *scr = lv_scr_act();
    lv_obj_set_style_bg_color(scr, lv_color_black(), 0);
    lv_obj_set_style_pad_all(scr, 4, 0);

    // ── Status line (top, 24px) ────────────────────────────────────────
    lbl_status = lv_label_create(scr);
    lv_label_set_text(lbl_status, "WiFi: --");
    lv_obj_align(lbl_status, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_set_width(lbl_status, 312);
    lv_label_set_long_mode(lbl_status, LV_LABEL_LONG_CLIP);
    lv_obj_set_style_text_color(lbl_status, lv_color_make(0x40, 0xFF, 0x40), 0);
    lv_obj_set_style_text_font(lbl_status, &lv_font_montserrat_14, 0);

    // ── Voice section (24..80px) ───────────────────────────────────────

    // Listening indicator
    lbl_listening = lv_label_create(scr);
    lv_label_set_text(lbl_listening, LV_SYMBOL_AUDIO " IDLE");
    lv_obj_align(lbl_listening, LV_ALIGN_TOP_LEFT, 0, 22);
    lv_obj_set_style_text_color(lbl_listening, lv_color_make(0x60, 0x60, 0x60), 0);
    lv_obj_set_style_text_font(lbl_listening, &lv_font_montserrat_18, 0);

    // RMS bar
    bar_rms = lv_bar_create(scr);
    lv_obj_set_size(bar_rms, 200, 12);
    lv_obj_align(bar_rms, LV_ALIGN_TOP_LEFT, 0, 48);
    lv_bar_set_range(bar_rms, 0, 100);
    lv_bar_set_value(bar_rms, 0, LV_ANIM_OFF);
    lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x20, 0x20, 0x30), LV_PART_MAIN);
    lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x00, 0xC0, 0x60), LV_PART_INDICATOR);

    // RMS numeric
    lbl_rms = lv_label_create(scr);
    lv_label_set_text(lbl_rms, "0.00");
    lv_obj_align(lbl_rms, LV_ALIGN_TOP_LEFT, 210, 46);
    lv_obj_set_style_text_color(lbl_rms, lv_color_make(0x60, 0x80, 0x60), 0);
    lv_obj_set_style_text_font(lbl_rms, &lv_font_montserrat_14, 0);

    // ── Result area (64..170px) ────────────────────────────────────────
    lbl_result = lv_label_create(scr);
    lv_label_set_text(lbl_result, "");
    lv_obj_align(lbl_result, LV_ALIGN_TOP_LEFT, 0, 66);
    lv_obj_set_width(lbl_result, 312);
    lv_obj_set_height(lbl_result, 108);
    lv_label_set_long_mode(lbl_result, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(lbl_result, lv_color_white(), 0);
    lv_obj_set_style_text_font(lbl_result, &lv_font_montserrat_18, 0);

    // ── Log area (bottom 25%, 180..240) ────────────────────────────────
    ta_log = lv_textarea_create(scr);
    lv_obj_set_size(ta_log, 312, 56);
    lv_obj_align(ta_log, LV_ALIGN_BOTTOM_LEFT, 0, 0);
    lv_textarea_set_text(ta_log, "");
    lv_obj_set_style_bg_color(ta_log, lv_color_make(0x08, 0x08, 0x10), 0);
    lv_obj_set_style_text_color(ta_log, lv_color_make(0x70, 0x70, 0x70), 0);
    lv_obj_set_style_text_font(ta_log, &lv_font_montserrat_14, 0);
    lv_obj_set_style_border_width(ta_log, 0, 0);
    lv_obj_set_style_pad_all(ta_log, 2, 0);
    lv_textarea_set_cursor_click_pos(ta_log, false);
    lv_obj_clear_flag(ta_log, LV_OBJ_FLAG_CLICK_FOCUSABLE);

    bsp_display_unlock();
    ESP_LOGI(TAG, "Voice UI ready (320x240)");
}

// ── Status updates ─────────────────────────────────────────────────────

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

    if (strcmp(status, "Connected") == 0) {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0x40, 0xFF, 0x40), 0);
    } else if (strstr(status, "Retry") || strstr(status, "Connect")) {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0xFF, 0xFF, 0x00), 0);
    } else {
        lv_obj_set_style_text_color(lbl_status, lv_color_make(0xFF, 0x80, 0x00), 0);
    }
    bsp_display_unlock();
}

// ── Voice UI ───────────────────────────────────────────────────────────

void ui_set_result(const char *text)
{
    bsp_display_lock(0);
    lv_label_set_text(lbl_result, text);
    bsp_display_unlock();
}

void ui_set_rms(float rms)
{
    bsp_display_lock(0);
    int bar_val = (int)(rms * 500.0f); // scale: 0.0-0.2 → 0-100
    if (bar_val > 100) bar_val = 100;
    lv_bar_set_value(bar_rms, bar_val, LV_ANIM_OFF);

    char buf[8];
    snprintf(buf, sizeof(buf), "%.2f", (double)rms);
    lv_label_set_text(lbl_rms, buf);

    // Color: green if speaking level, dim if quiet
    if (rms > 0.06f) {
        lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x00, 0xFF, 0x60), LV_PART_INDICATOR);
    } else {
        lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x00, 0x80, 0x40), LV_PART_INDICATOR);
    }
    bsp_display_unlock();
}

void ui_set_listening(int state)
{
    bsp_display_lock(0);
    if (state == 2) {
        // Muted
        lv_label_set_text(lbl_listening, LV_SYMBOL_MUTE " MUTED");
        lv_obj_set_style_text_color(lbl_listening, lv_color_make(0xFF, 0x80, 0x00), 0);
    } else if (state == 1) {
        // Listening
        lv_label_set_text(lbl_listening, LV_SYMBOL_AUDIO " LISTENING");
        lv_obj_set_style_text_color(lbl_listening, lv_color_make(0xFF, 0x40, 0x40), 0);
    } else {
        // Idle
        lv_label_set_text(lbl_listening, LV_SYMBOL_AUDIO " IDLE");
        lv_obj_set_style_text_color(lbl_listening, lv_color_make(0x60, 0x60, 0x60), 0);
    }
    bsp_display_unlock();
}

// ── Log ────────────────────────────────────────────────────────────────

void ui_log(const char *line)
{
    bsp_display_lock(0);
    lv_textarea_add_text(ta_log, line);
    lv_textarea_add_text(ta_log, "\n");

    const char *text = lv_textarea_get_text(ta_log);
    if (text && strlen(text) > 300) {
        const char *trim = text + strlen(text) - 250;
        const char *nl = strchr(trim, '\n');
        if (nl) lv_textarea_set_text(ta_log, nl + 1);
    }
    lv_textarea_set_cursor_pos(ta_log, LV_TEXTAREA_CURSOR_LAST);
    bsp_display_unlock();

    ESP_LOGI("node", "%s", line);
}

// Legacy RTT display — just log it
void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)
{
    (void)rtt_ms; (void)avg_ms; (void)seq;
    // Silently ignored — no RTT panel in voice UI
}
