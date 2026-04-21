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
static lv_obj_t *btn_talk = nullptr;      // touch talk button (bottom third)
static lv_obj_t *lbl_talk = nullptr;      // label inside button
static lv_obj_t *bar_rms = nullptr;       // RMS level bar
static lv_obj_t *lbl_rms = nullptr;       // RMS numeric
static lv_obj_t *lbl_asr = nullptr;       // SVC_FEEDBACK AsrResult (transcript, wraps)
static lv_obj_t *lbl_infer = nullptr;     // SVC_FEEDBACK InferResult (thinker reply, wraps)

// Touch talk button state — polled by Rust via ui_talk_pressed()
static volatile int touch_talk_state = 0;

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

// ── Button event callback ──────────────────────────────────────────────
static void talk_btn_event_cb(lv_event_t *e)
{
    lv_event_code_t code = lv_event_get_code(e);
    if (code == LV_EVENT_PRESSED) {
        touch_talk_state = 1;
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xFF, 0x30, 0x30), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0xFF, 0x60, 0x60), 0);
        ESP_LOGI(TAG, "touch PRESSED");
    } else if (code == LV_EVENT_RELEASED) {
        touch_talk_state = 0;
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xC0, 0x20, 0x20), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0x40, 0xC0, 0x40), 0);
        ESP_LOGI(TAG, "touch RELEASED");
    } else if (code == LV_EVENT_PRESS_LOST) {
        touch_talk_state = 0;
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xC0, 0x20, 0x20), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0x40, 0xC0, 0x40), 0);
        ESP_LOGI(TAG, "touch PRESS_LOST");
    }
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

    // ── Status line (top, ~18px) ───────────────────────────────────────
    lbl_status = lv_label_create(scr);
    lv_label_set_text(lbl_status, "WiFi: --");
    lv_obj_align(lbl_status, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_set_width(lbl_status, 312);
    lv_label_set_long_mode(lbl_status, LV_LABEL_LONG_CLIP);
    lv_obj_set_style_text_color(lbl_status, lv_color_make(0x40, 0xFF, 0x40), 0);
    lv_obj_set_style_text_font(lbl_status, &lv_font_montserrat_14, 0);

    // ── RMS bar (below status) ───────────────────────────────────────
    bar_rms = lv_bar_create(scr);
    lv_obj_set_size(bar_rms, 200, 10);
    lv_obj_align(bar_rms, LV_ALIGN_TOP_LEFT, 0, 20);
    lv_bar_set_range(bar_rms, 0, 100);
    lv_bar_set_value(bar_rms, 0, LV_ANIM_OFF);
    lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x20, 0x20, 0x30), LV_PART_MAIN);
    lv_obj_set_style_bg_color(bar_rms, lv_color_make(0x00, 0xC0, 0x60), LV_PART_INDICATOR);

    lbl_rms = lv_label_create(scr);
    lv_label_set_text(lbl_rms, "0.00");
    lv_obj_align(lbl_rms, LV_ALIGN_TOP_LEFT, 210, 18);
    lv_obj_set_style_text_color(lbl_rms, lv_color_make(0x60, 0x80, 0x60), 0);
    lv_obj_set_style_text_font(lbl_rms, &lv_font_montserrat_14, 0);

    // ── Feedback area: full open band between RMS row and TALK button ─
    // y=36..170 is free (134 px). AsrResult (transcript) takes the top
    // slice; InferResult (thinker reply) takes the rest. Both word-wrap.
    lbl_asr = lv_label_create(scr);
    lv_label_set_text(lbl_asr, "");
    lv_obj_align(lbl_asr, LV_ALIGN_TOP_LEFT, 0, 36);
    lv_obj_set_width(lbl_asr, 312);
    lv_obj_set_height(lbl_asr, 44);  // ~2-3 lines of montserrat_14
    lv_label_set_long_mode(lbl_asr, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(lbl_asr, lv_color_make(0x60, 0xD0, 0xE0), 0);
    lv_obj_set_style_text_font(lbl_asr, &lv_font_montserrat_14, 0);

    lbl_infer = lv_label_create(scr);
    lv_label_set_text(lbl_infer, "");
    lv_obj_align(lbl_infer, LV_ALIGN_TOP_LEFT, 0, 84);
    lv_obj_set_width(lbl_infer, 312);
    lv_obj_set_height(lbl_infer, 86);  // ~5 lines of montserrat_14
    lv_label_set_long_mode(lbl_infer, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(lbl_infer, lv_color_white(), 0);
    lv_obj_set_style_text_font(lbl_infer, &lv_font_montserrat_14, 0);

    // ── Talk button (bottom third, y=175..225 on 240px screen) ─────────
    btn_talk = lv_obj_create(scr);
    lv_obj_set_size(btn_talk, 200, 50);
    lv_obj_align(btn_talk, LV_ALIGN_TOP_MID, 0, 175);
    lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xC0, 0x20, 0x20), 0);
    lv_obj_set_style_bg_opa(btn_talk, LV_OPA_COVER, 0);
    lv_obj_set_style_border_color(btn_talk, lv_color_make(0x40, 0xC0, 0x40), 0);
    lv_obj_set_style_border_width(btn_talk, 2, 0);
    lv_obj_set_style_border_opa(btn_talk, LV_OPA_COVER, 0);
    lv_obj_set_style_radius(btn_talk, 10, 0);
    lv_obj_set_style_pad_all(btn_talk, 0, 0);
    lv_obj_clear_flag(btn_talk, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(btn_talk, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(btn_talk, talk_btn_event_cb, LV_EVENT_ALL, nullptr);

    lbl_talk = lv_label_create(btn_talk);
    lv_label_set_text(lbl_talk, LV_SYMBOL_AUDIO " TALK");
    lv_obj_center(lbl_talk);
    lv_obj_set_style_text_font(lbl_talk, &lv_font_montserrat_18, 0);
    lv_obj_set_style_text_color(lbl_talk, lv_color_white(), 0);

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

// Legacy: the old asr_engine standalone sent {"type":"Result",…} for the
// final text. With SVC_FEEDBACK the transcript/reply land on lbl_asr/
// lbl_infer instead, and the on-screen result pane is gone. Kept as a
// no-op shim so the FFI still links; transient voice-state strings
// ("Listening…", "Processing…") are absorbed here too — the TALK button
// color already communicates that state.
void ui_set_result(const char *text)
{
    (void)text;
}

// Truncate at a UTF-8 char boundary, not mid-multibyte.
static void truncate_utf8(char *dst, size_t dst_cap, const char *src, size_t max_chars)
{
    size_t written = 0;
    size_t chars = 0;
    for (const unsigned char *p = (const unsigned char *)src; *p; ) {
        size_t step = 1;
        if ((*p & 0xE0) == 0xC0) step = 2;
        else if ((*p & 0xF0) == 0xE0) step = 3;
        else if ((*p & 0xF8) == 0xF0) step = 4;
        if (chars >= max_chars) break;
        if (written + step + 4 >= dst_cap) break; // leave room for "..." + NUL
        for (size_t i = 0; i < step && p[i]; i++) dst[written++] = (char)p[i];
        p += step;
        chars++;
    }
    // Add ellipsis if we truncated
    const unsigned char *tail = (const unsigned char *)src;
    size_t tail_chars = 0;
    while (*tail) {
        size_t step = 1;
        if ((*tail & 0xE0) == 0xC0) step = 2;
        else if ((*tail & 0xF0) == 0xE0) step = 3;
        else if ((*tail & 0xF8) == 0xF0) step = 4;
        tail += step;
        tail_chars++;
    }
    if (tail_chars > chars && written + 3 < dst_cap) {
        dst[written++] = '.'; dst[written++] = '.'; dst[written++] = '.';
    }
    dst[written] = 0;
}

// Safety cap to keep runaway remote text out of LVGL. The labels have
// fixed heights and word-wrap; anything past the visible ~5 lines is
// clipped by LVGL anyway, but the cap bounds heap for the buf copy.
#define UI_FEEDBACK_MAX_CHARS 512

void ui_set_asr_text(const char *text)
{
    char buf[UI_FEEDBACK_MAX_CHARS * 4 + 4];
    truncate_utf8(buf, sizeof(buf), text ? text : "", UI_FEEDBACK_MAX_CHARS);
    bsp_display_lock(0);
    lv_label_set_text(lbl_asr, buf);
    bsp_display_unlock();
}

void ui_set_infer_text(const char *text)
{
    char buf[UI_FEEDBACK_MAX_CHARS * 4 + 4];
    truncate_utf8(buf, sizeof(buf), text ? text : "", UI_FEEDBACK_MAX_CHARS);
    bsp_display_lock(0);
    lv_label_set_text(lbl_infer, buf);
    bsp_display_unlock();
}

void ui_set_rms(float rms, float elapsed_s)
{
    bsp_display_lock(0);
    int bar_val = (int)(rms * 500.0f); // scale: 0.0-0.2 → 0-100
    if (bar_val > 100) bar_val = 100;
    lv_bar_set_value(bar_rms, bar_val, LV_ANIM_OFF);

    char buf[16];
    if (elapsed_s > 0.0f) {
        snprintf(buf, sizeof(buf), "%.1fs", (double)elapsed_s);
    } else {
        snprintf(buf, sizeof(buf), "%.2f", (double)rms);
    }
    lv_label_set_text(lbl_rms, buf);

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
    lv_obj_clear_state(btn_talk, LV_STATE_PRESSED);
    if (state == 2) {
        // Muted
        lv_label_set_text(lbl_talk, LV_SYMBOL_MUTE " MUTED");
        lv_obj_set_style_text_color(lbl_talk, lv_color_make(0xFF, 0x80, 0x00), 0);
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0x40, 0x20, 0x10), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0x80, 0x60, 0x20), 0);
    } else if (state == 1) {
        // Listening — bright red
        lv_label_set_text(lbl_talk, LV_SYMBOL_AUDIO " LISTENING");
        lv_obj_set_style_text_color(lbl_talk, lv_color_white(), 0);
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xE0, 0x20, 0x20), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0xFF, 0x40, 0x40), 0);
    } else {
        // Idle — matches initial button color
        lv_label_set_text(lbl_talk, LV_SYMBOL_AUDIO " TALK");
        lv_obj_set_style_text_color(lbl_talk, lv_color_white(), 0);
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xC0, 0x20, 0x20), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0x40, 0xC0, 0x40), 0);
    }
    bsp_display_unlock();
}

int ui_talk_pressed(void)
{
    return touch_talk_state;
}

// ── Log (serial-only; on-screen log pane was removed) ──────────────────

void ui_log(const char *line)
{
    ESP_LOGI("node", "%s", line);
}

// Legacy RTT display — just log it
void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)
{
    (void)rtt_ms; (void)avg_ms; (void)seq;
}
