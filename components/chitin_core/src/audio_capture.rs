//! Audio capture from ESP32-S3-BOX-3 I2S microphone.
//! Reads 16kHz mono i16 samples, converts to f32, runs simple RMS VAD.

// C++ BSP audio + button functions
extern "C" {
    fn audio_capture_init() -> i32;
    fn audio_capture_read(buf: *mut i16, num_samples: i32) -> i32;
    fn audio_button_pressed() -> i32;
    fn audio_is_muted() -> i32;
}

/// Returns true if the talk button (red circle) is held and mic is not muted.
pub fn button_pressed() -> bool {
    unsafe { audio_button_pressed() != 0 }
}

/// Returns true if the mic is muted (mute button toggled).
pub fn is_muted() -> bool {
    unsafe { audio_is_muted() != 0 }
}

const SAMPLE_RATE: u32 = 16000;
const CHUNK_SAMPLES: usize = 320; // 20ms at 16kHz

/// Initialize the microphone. Call once at startup.
pub fn init() -> bool {
    unsafe { audio_capture_init() == 0 }
}

/// Read raw i16 samples into a pre-allocated buffer. Returns true on success.
pub fn read_raw(buf: &mut [i16]) -> bool {
    let n = unsafe { audio_capture_read(buf.as_mut_ptr(), buf.len() as i32) };
    n > 0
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

