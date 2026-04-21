#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

void ui_init(void);
void ui_set_wifi_status(const char *status);
void ui_set_connection_status(const char *status);
void ui_log(const char *line);

// Voice UI
void ui_set_result(const char *text);
void ui_set_rms(float rms, float elapsed_s);
void ui_set_listening(int active);
int  ui_talk_pressed(void);

// Recording lifecycle is owned by the LVGL task (display_ui.cpp) +
// audio_capture task (audio_capture.cpp). See audio_capture.h for the
// audio_record_* API Rust uses to drain a completed buffer.

// SVC_FEEDBACK (AsrResult partial + InferResult final, truncated)
void ui_set_asr_text(const char *text);
void ui_set_infer_text(const char *text);

// Legacy (kept for ping_pong compat, maps to ui_log)
void ui_update_rtt(uint32_t rtt_ms, uint32_t avg_ms, uint32_t seq);

#ifdef __cplusplus
}
#endif
