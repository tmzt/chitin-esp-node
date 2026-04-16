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

#ifdef __cplusplus
}
#endif
