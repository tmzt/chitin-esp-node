#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Initialize I2S audio, microphone codec, and mute button.
int audio_capture_init(void);

/// Read audio samples from the microphone.
/// Fills `buf` with `num_samples` int16 samples at 16kHz mono.
/// Returns number of samples actually read, or -1 on error.
int audio_capture_read(int16_t *buf, int num_samples);

/// Returns 1 if the talk button (red circle) is held and mic is not muted.
int audio_button_pressed(void);

/// Returns 1 if the mic is muted (mute button toggled).
int audio_is_muted(void);

// ── Recording control ──────────────────────────────────────────────────
// The LVGL task owns the hold-to-record timer (see display_ui.cpp) and
// drives the recording lifecycle on this side: start → (capture task
// fills the shared buffer) → stop → peek → release. Rust drains the
// ready buffer from its node loop.

/// Begin recording into the shared buffer. No-op if already active,
/// buffer pending, or mic is muted.
void audio_record_start(void);

/// Stop recording. Capture task flushes the last chunk and flips the
/// ready flag. No-op if not active.
void audio_record_stop(void);

/// If a completed recording is ready, returns a pointer to the shared
/// i16 buffer and writes the sample count to *samples_out. Returns
/// nullptr with *samples_out = 0 when nothing is ready. The pointer is
/// valid until the next audio_record_release() call.
const int16_t *audio_record_peek(int *samples_out);

/// Mark the ready buffer as consumed; allows a new audio_record_start().
void audio_record_release(void);

#ifdef __cplusplus
}
#endif
