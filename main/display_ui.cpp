#include "display_ui.h"
#include "audio_capture.h"
#include "sensor_state.h"
#include "sensor_task.h"

#include <cstdio>
#include <cstring>
#include <cmath>
#include <inttypes.h>
#include "esp_log.h"
#include "esp_timer.h"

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
static lv_obj_t *pane_feedback = nullptr; // scrollable column of AsrResult/InferResult messages

// SVC_FEEDBACK message history cap — keep memory bounded as messages accumulate.
#define FEEDBACK_MAX_MESSAGES 12

// Touch talk button — polled by Rust via ui_talk_pressed().
// TT21100 on the BOX-3 can report a brief finger-up blip mid-hold. To
// avoid that looking like a release to the Rust poll loop, we bridge any
// release with a short debounce window before reporting "not pressed".
static volatile int touch_talk_state = 0;
static volatile uint32_t last_release_ms = 0;
#define TALK_RELEASE_DEBOUNCE_MS 200

// Hold-to-record: a one-shot LVGL timer armed on PRESSED, cancelled on
// RELEASED/PRESS_LOST. When it fires we kick audio_record_start() directly;
// the audio capture task (in audio_capture.cpp) fills the shared buffer.
// On release we call audio_record_stop() which flips the capture task into
// "flush last chunk + mark ready". Rust drains via audio_record_peek().
static lv_timer_t *hold_timer = nullptr;
static bool record_active = false;    // true between audio_record_start and _stop
#define HOLD_RECORD_TRIGGER_MS 2000

static inline uint32_t now_ms_mono(void) {
    return (uint32_t)(esp_timer_get_time() / 1000);
}

static void hold_timer_cb(lv_timer_t *)
{
    // One-shot: clear our handle so RELEASED doesn't try to re-delete.
    hold_timer = nullptr;
    ESP_LOGI(TAG, "hold timer fired → record start");
    audio_record_start();
    record_active = true;
}

// ── Status strings ─────────────────────────────────────────────────────
static char wifi_str[24] = "WiFi: --";
static char conn_str[32] = "";

static void format_battery(char *out, size_t out_sz)
{
    uint32_t flags = sensor_flags();
    if (!(flags & SENSOR_FLAG_BATTERY_PRESENT)) { out[0] = 0; return; }
    float pct = sensor_soc_pct();
    const char *charge = (flags & SENSOR_FLAG_CHARGING) ? "+" : "";
    if (!std::isnan(pct)) {
        snprintf(out, out_sz, " | %.0f%%%s", (double)pct, charge);
    } else {
        out[0] = 0;
    }
}

static void refresh_status()
{
    char batt[16];
    format_battery(batt, sizeof(batt));

    char buf[96];
    if (conn_str[0]) {
        snprintf(buf, sizeof(buf), "%s | %s%s", wifi_str, conn_str, batt);
    } else {
        snprintf(buf, sizeof(buf), "%s%s", wifi_str, batt);
    }
    lv_label_set_text(lbl_status, buf);
}

// Called by an LVGL timer — refreshes the status line so battery SoC
// drawn alongside WiFi / conn state updates without any external trigger.
static void status_tick_cb(lv_timer_t *)
{
    refresh_status();
}

// ── Button event callback ──────────────────────────────────────────────
static void talk_btn_event_cb(lv_event_t *e)
{
    lv_event_code_t code = lv_event_get_code(e);
    if (code == LV_EVENT_PRESSED) {
        touch_talk_state = 1;
        last_release_ms = 0; // invalidate pending debounce
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xFF, 0x30, 0x30), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0xFF, 0x60, 0x60), 0);
        ESP_LOGI(TAG, "touch PRESSED — arming %dms hold timer", HOLD_RECORD_TRIGGER_MS);
        // Arm the one-shot hold timer. If it's somehow already alive
        // (double PRESSED without intervening RELEASED), replace it.
        if (hold_timer) { lv_timer_del(hold_timer); hold_timer = nullptr; }
        hold_timer = lv_timer_create(hold_timer_cb, HOLD_RECORD_TRIGGER_MS, nullptr);
        lv_timer_set_repeat_count(hold_timer, 1);
    } else if (code == LV_EVENT_RELEASED || code == LV_EVENT_PRESS_LOST) {
        touch_talk_state = 0;
        last_release_ms = now_ms_mono();
        lv_obj_set_style_bg_color(btn_talk, lv_color_make(0xC0, 0x20, 0x20), 0);
        lv_obj_set_style_border_color(btn_talk, lv_color_make(0x40, 0xC0, 0x40), 0);
        ESP_LOGI(TAG, "touch %s", code == LV_EVENT_RELEASED ? "RELEASED" : "PRESS_LOST");
        // Cancel any pending hold timer — short press = no record request.
        if (hold_timer) {
            lv_timer_del(hold_timer);
            hold_timer = nullptr;
        }
        // If a recording was in progress, stop it — capture task flushes
        // and marks ready for Rust.
        if (record_active) {
            record_active = false;
            audio_record_stop();
        }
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
    // Prevent the screen from swallowing touch holds as scroll gestures —
    // otherwise any tiny finger drift on btn_talk gets re-interpreted as a
    // vertical scroll and the button press is cancelled / released early.
    lv_obj_clear_flag(scr, LV_OBJ_FLAG_SCROLLABLE);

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

    // ── Feedback pane: scrollable column of AsrResult / InferResult ───
    // Fills the open band between RMS row and TALK button (y=36..170, 134 px).
    // Each incoming SVC_FEEDBACK message appends a new child label with
    // per-kind color + optional indent; newest is auto-scrolled into view.
    pane_feedback = lv_obj_create(scr);
    lv_obj_set_size(pane_feedback, 312, 134);
    lv_obj_align(pane_feedback, LV_ALIGN_TOP_LEFT, 0, 36);
    lv_obj_set_style_bg_opa(pane_feedback, LV_OPA_TRANSP, 0);
    lv_obj_set_style_border_width(pane_feedback, 0, 0);
    lv_obj_set_style_pad_all(pane_feedback, 2, 0);
    lv_obj_set_style_pad_row(pane_feedback, 6, 0); // vertical gap between messages
    lv_obj_set_layout(pane_feedback, LV_LAYOUT_FLEX);
    lv_obj_set_flex_flow(pane_feedback, LV_FLEX_FLOW_COLUMN);
    lv_obj_set_flex_align(pane_feedback, LV_FLEX_ALIGN_START, LV_FLEX_ALIGN_START, LV_FLEX_ALIGN_START);
    lv_obj_set_scroll_dir(pane_feedback, LV_DIR_VER);
    lv_obj_clear_flag(pane_feedback, LV_OBJ_FLAG_SCROLL_ELASTIC);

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
    lv_obj_clear_flag(btn_talk, LV_OBJ_FLAG_SCROLL_CHAIN); // don't bubble scroll events to parents
    lv_obj_add_flag(btn_talk, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_flag(btn_talk, LV_OBJ_FLAG_PRESS_LOCK);     // keep "pressed" through small drifts
    lv_obj_add_event_cb(btn_talk, talk_btn_event_cb, LV_EVENT_ALL, nullptr);

    lbl_talk = lv_label_create(btn_talk);
    lv_label_set_text(lbl_talk, LV_SYMBOL_AUDIO " TALK");
    lv_obj_center(lbl_talk);
    lv_obj_set_style_text_font(lbl_talk, &lv_font_montserrat_18, 0);
    lv_obj_set_style_text_color(lbl_talk, lv_color_white(), 0);

    // 3-second refresh for the status line so battery SoC (if present)
    // tracks the sensor task without external triggers.
    lv_timer_create(status_tick_cb, 3000, nullptr);

    bsp_display_unlock();
    ESP_LOGI(TAG, "Voice UI ready (320x240)");

    // Kick off background sensor polling (no-op on non-BOX-3 builds).
    sensor_task_start();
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

// Safety cap for a single feedback message (the pane is scrollable, but
// any one message could still be absurdly long on the wire).
#define UI_FEEDBACK_MAX_CHARS 512

// Message kind for append_feedback — controls color + indent.
typedef enum {
    FEEDBACK_USER,      // AsrResult: what was heard.  Cyan, no indent.
    FEEDBACK_ASSISTANT, // InferResult: thinker reply. White, 4 px indent.
} feedback_kind_t;

// Append a message to pane_feedback. Caller holds bsp_display_lock.
// Trims oldest children if we exceed FEEDBACK_MAX_MESSAGES.
static void append_feedback(feedback_kind_t kind, const char *text)
{
    if (!pane_feedback) return;

    // Evict oldest until we have room for one more.
    while (lv_obj_get_child_cnt(pane_feedback) >= FEEDBACK_MAX_MESSAGES) {
        lv_obj_t *oldest = lv_obj_get_child(pane_feedback, 0);
        if (!oldest) break;
        lv_obj_del(oldest);
    }

    lv_obj_t *msg = lv_label_create(pane_feedback);
    lv_label_set_text(msg, text ? text : "");
    lv_label_set_long_mode(msg, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_font(msg, &lv_font_montserrat_14, 0);
    // Width = pane inner width minus pane padding (2 each side) and any indent.
    int indent = (kind == FEEDBACK_ASSISTANT) ? 4 : 0;
    lv_obj_set_width(msg, 312 - 4 - indent);
    if (indent > 0) {
        lv_obj_set_style_pad_left(msg, indent, 0);
    }

    if (kind == FEEDBACK_USER) {
        lv_obj_set_style_text_color(msg, lv_color_make(0x60, 0xD0, 0xE0), 0);  // cyan
    } else {
        lv_obj_set_style_text_color(msg, lv_color_white(), 0);
    }

    // Scroll newest into view.
    lv_obj_scroll_to_view(msg, LV_ANIM_OFF);
}

void ui_set_asr_text(const char *text)
{
    char buf[UI_FEEDBACK_MAX_CHARS * 4 + 4];
    truncate_utf8(buf, sizeof(buf), text ? text : "", UI_FEEDBACK_MAX_CHARS);
    bsp_display_lock(0);
    append_feedback(FEEDBACK_USER, buf);
    bsp_display_unlock();
}

void ui_set_infer_text(const char *text)
{
    char buf[UI_FEEDBACK_MAX_CHARS * 4 + 4];
    truncate_utf8(buf, sizeof(buf), text ? text : "", UI_FEEDBACK_MAX_CHARS);
    bsp_display_lock(0);
    append_feedback(FEEDBACK_ASSISTANT, buf);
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
    if (touch_talk_state) return 1;
    // Bridge a brief release: if the finger reported lift <200 ms ago and
    // no new press has invalidated the window, treat the hold as ongoing.
    // A genuine lift still releases after the window expires.
    if (last_release_ms) {
        uint32_t elapsed = now_ms_mono() - last_release_ms;
        if (elapsed < TALK_RELEASE_DEBOUNCE_MS) return 1;
    }
    return 0;
}


// ── Log (serial-only; on-screen log pane was removed) ──────────────────
// ui_log is called by Rust via FFI (ui.log("…")) — tag "rs" so Rust-
// originated log lines stand out from C++ tags (ui / audio / sensor).
void ui_log(const char *line)
{
    ESP_LOGI("rs", "%s", line);
}

// Legacy RTT display — just log it
void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq)
{
    (void)rtt_ms; (void)avg_ms; (void)seq;
}
