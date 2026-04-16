#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Initialize I2S audio and microphone codec. Call once at startup.
int audio_capture_init(void);

/// Read audio samples from the microphone.
/// Fills `buf` with `num_samples` int16 samples at 16kHz mono.
/// Returns number of samples actually read, or -1 on error.
int audio_capture_read(int16_t *buf, int num_samples);

#ifdef __cplusplus
}
#endif
