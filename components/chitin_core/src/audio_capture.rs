//! Audio capture from ESP32-S3-BOX-3 I2S microphone.
//! Reads 16kHz mono i16 samples, converts to f32, runs simple RMS VAD.

// C++ BSP audio + button functions
extern "C" {
    fn audio_capture_init() -> i32;
    fn audio_capture_read(buf: *mut i16, num_samples: i32) -> i32;
    fn audio_button_pressed() -> i32;
    fn audio_is_muted() -> i32;

    // Recording lifecycle — driven by the LVGL task (hold timer +
    // button release) and the audio capture task in C++.
    fn audio_record_peek(samples_out: *mut i32) -> *const i16;
    fn audio_record_release();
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

/// If the C++ capture task has a completed recording ready, call `f` with
/// a slice view of the shared buffer, then release it. Returns `Some(R)`
/// if a recording was consumed, `None` otherwise. The slice is only valid
/// within `f` — do not retain references past return.
pub fn with_ready_recording<R>(f: impl FnOnce(&[i16]) -> R) -> Option<R> {
    let mut n: i32 = 0;
    let ptr = unsafe { audio_record_peek(&mut n as *mut i32) };
    if ptr.is_null() || n <= 0 { return None; }
    // SAFETY: C++ guarantees the pointer is valid for `n` i16s until the
    // next audio_record_release() or audio_record_start(). We're the sole
    // reader (single-threaded Rust node loop), and we release before
    // returning so no one else can invalidate it mid-use.
    let slice = unsafe { std::slice::from_raw_parts(ptr, n as usize) };
    let result = f(slice);
    unsafe { audio_record_release(); }
    Some(result)
}

