//! Audio capture from ESP32-S3-BOX-3 I2S microphone.
//! Reads 16kHz mono i16 samples, converts to f32, runs simple RMS VAD.

use crate::ffi::UiHandle;

// C++ BSP audio functions
extern "C" {
    fn audio_capture_init() -> i32;
    fn audio_capture_read(buf: *mut i16, num_samples: i32) -> i32;
}

const SAMPLE_RATE: u32 = 16000;
const CHUNK_SAMPLES: usize = 320; // 20ms at 16kHz
const VAD_THRESHOLD: f32 = 0.06;
const SILENCE_TIMEOUT_MS: u32 = 1500;
const MIN_UTTERANCE_MS: u32 = 300;
const PREROLL_MS: u32 = 150;

/// Initialize the microphone. Call once at startup.
pub fn init() -> bool {
    unsafe { audio_capture_init() == 0 }
}

/// Read one chunk (20ms) of audio. Returns f32 samples and RMS.
pub fn read_chunk() -> Option<(Vec<f32>, f32)> {
    let mut i16_buf = [0i16; CHUNK_SAMPLES];
    let n = unsafe { audio_capture_read(i16_buf.as_mut_ptr(), CHUNK_SAMPLES as i32) };
    if n <= 0 { return None; }

    let samples: Vec<f32> = i16_buf[..n as usize]
        .iter()
        .map(|&s| s as f32 / 32768.0)
        .collect();

    let rms = if samples.is_empty() { 0.0 } else {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    };

    Some((samples, rms))
}

/// Capture a complete utterance using VAD.
/// Blocks until speech is detected and silence follows.
/// Updates UI with RMS readings.
/// Returns the complete utterance as f32 samples.
pub fn capture_utterance(ui: &UiHandle) -> Vec<f32> {
    let silence_chunks = (SILENCE_TIMEOUT_MS * SAMPLE_RATE / 1000 / CHUNK_SAMPLES as u32) as usize;
    let min_chunks = (MIN_UTTERANCE_MS * SAMPLE_RATE / 1000 / CHUNK_SAMPLES as u32) as usize;
    let preroll_chunks = (PREROLL_MS * SAMPLE_RATE / 1000 / CHUNK_SAMPLES as u32) as usize;

    let mut preroll: Vec<Vec<f32>> = Vec::new();
    let mut utterance: Vec<f32> = Vec::new();
    let mut speaking = false;
    let mut silence_count: usize = 0;

    ui.set_listening(true);

    loop {
        let Some((chunk, rms)) = read_chunk() else {
            // Read failed — brief delay and retry
            unsafe { esp_idf_sys::vTaskDelay(1); }
            continue;
        };

        ui.set_rms(rms);

        if !speaking {
            if rms >= VAD_THRESHOLD {
                // Speech onset
                speaking = true;
                silence_count = 0;
                utterance.clear();
                // Add preroll
                for p in &preroll {
                    utterance.extend_from_slice(p);
                }
                utterance.extend_from_slice(&chunk);
                preroll.clear();
            } else {
                // Buffer preroll
                preroll.push(chunk);
                if preroll.len() > preroll_chunks {
                    preroll.remove(0);
                }
            }
        } else {
            utterance.extend_from_slice(&chunk);

            if rms >= VAD_THRESHOLD {
                silence_count = 0;
            } else {
                silence_count += 1;
            }

            if silence_count >= silence_chunks {
                // End of utterance
                let chunks = utterance.len() / CHUNK_SAMPLES;
                if chunks >= min_chunks {
                    ui.set_listening(false);
                    let duration = utterance.len() as f32 / SAMPLE_RATE as f32;
                    ui.log(&format!("{:.1}s audio", duration));
                    return utterance;
                }
                // Too short — reset
                speaking = false;
                silence_count = 0;
                utterance.clear();
            }
        }

        // Feed watchdog
        unsafe { esp_idf_sys::esp_task_wdt_reset(); }
    }
}
