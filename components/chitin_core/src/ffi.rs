use std::ffi::c_char;

// C++ display/wifi functions (defined in main/display_ui.cpp and main/wifi_station.cpp)
extern "C" {
    pub fn ui_init();
    pub fn ui_set_wifi_status(status: *const c_char);
    pub fn ui_set_connection_status(status: *const c_char);
    pub fn ui_update_rtt(rtt_ms: u32, avg_ms: u32, seq: u32);
    pub fn ui_log(line: *const c_char);
    pub fn ui_set_result(text: *const c_char);
    pub fn ui_set_asr_text(text: *const c_char);
    pub fn ui_set_infer_text(text: *const c_char);
    pub fn ui_set_rms(rms: f32, elapsed_s: f32);
    pub fn ui_set_listening(active: i32);
    pub fn ui_talk_pressed() -> i32;
    pub fn ui_take_record_request() -> i32;
    pub fn wifi_station_init();
}

/// Safe wrapper for calling C++ UI functions from Rust.
pub struct UiHandle;

// All C++ UI functions acquire the LVGL mutex internally — safe from any thread.
unsafe impl Send for UiHandle {}
unsafe impl Sync for UiHandle {}

impl UiHandle {
    pub fn new() -> Self { Self }

    pub fn set_wifi_status(&self, status: &str) {
        let cstr = std::ffi::CString::new(status).unwrap_or_default();
        unsafe { ui_set_wifi_status(cstr.as_ptr()); }
    }

    pub fn set_connection_status(&self, status: &str) {
        let cstr = std::ffi::CString::new(status).unwrap_or_default();
        unsafe { ui_set_connection_status(cstr.as_ptr()); }
    }

    pub fn update_rtt(&self, rtt_ms: u32, avg_ms: u32, seq: u32) {
        unsafe { ui_update_rtt(rtt_ms, avg_ms, seq); }
    }

    pub fn log(&self, line: &str) {
        let cstr = std::ffi::CString::new(line).unwrap_or_default();
        unsafe { ui_log(cstr.as_ptr()); }
    }

    pub fn set_result(&self, text: &str) {
        let cstr = std::ffi::CString::new(text).unwrap_or_default();
        unsafe { ui_set_result(cstr.as_ptr()); }
    }

    pub fn set_asr_text(&self, text: &str) {
        let cstr = std::ffi::CString::new(text).unwrap_or_default();
        unsafe { ui_set_asr_text(cstr.as_ptr()); }
    }

    pub fn set_infer_text(&self, text: &str) {
        let cstr = std::ffi::CString::new(text).unwrap_or_default();
        unsafe { ui_set_infer_text(cstr.as_ptr()); }
    }

    pub fn set_rms(&self, rms: f32, elapsed_s: f32) {
        unsafe { ui_set_rms(rms, elapsed_s); }
    }

    pub fn set_mic_state(&self, state: MicState) {
        unsafe { ui_set_listening(state as i32); }
    }

    pub fn talk_pressed(&self) -> bool {
        unsafe { ui_talk_pressed() != 0 }
    }

    /// Returns true exactly once per hold-timer firing (drains the
    /// record-request latch in display_ui.cpp).
    pub fn take_record_request(&self) -> bool {
        unsafe { ui_take_record_request() != 0 }
    }
}

#[repr(i32)]
#[derive(Clone, Copy)]
pub enum MicState {
    Idle = 0,
    Listening = 1,
    Muted = 2,
}
