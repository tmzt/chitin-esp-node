use std::ffi::{c_char, CStr};
use std::os::raw::c_uint;

use crate::node;

/// Callback function pointers provided by the C++ UI layer.
/// Rust calls these to update the LVGL display.
#[repr(C)]
pub struct UiCallbacks {
    pub set_wifi_status: extern "C" fn(*const c_char),
    pub set_connection_status: extern "C" fn(*const c_char),
    pub update_rtt: extern "C" fn(u32, u32, u32),
    pub log: extern "C" fn(*const c_char),
}

/// Configuration passed from C++ to Rust at startup.
#[repr(C)]
pub struct NodeConfig {
    pub ip: *const c_char,
    pub port: u16,
    pub ping_interval_ms: u32,
}

impl NodeConfig {
    /// Get the concentrator IP as a Rust string slice.
    ///
    /// # Safety
    /// The `ip` pointer must be valid and null-terminated for the lifetime of the returned reference.
    pub unsafe fn ip_str(&self) -> &str {
        CStr::from_ptr(self.ip)
            .to_str()
            .unwrap_or("0.0.0.0")
    }
}

/// Safe wrapper around UiCallbacks for use in Rust code.
pub struct UiHandle {
    callbacks: *const UiCallbacks,
}

// UiHandle is Send because the callback function pointers are thread-safe
// (they acquire the LVGL mutex internally).
unsafe impl Send for UiHandle {}
unsafe impl Sync for UiHandle {}

impl UiHandle {
    pub fn new(callbacks: *const UiCallbacks) -> Self {
        Self { callbacks }
    }

    fn cb(&self) -> &UiCallbacks {
        unsafe { &*self.callbacks }
    }

    pub fn set_wifi_status(&self, status: &str) {
        let cstr = std::ffi::CString::new(status).unwrap_or_default();
        (self.cb().set_wifi_status)(cstr.as_ptr());
    }

    pub fn set_connection_status(&self, status: &str) {
        let cstr = std::ffi::CString::new(status).unwrap_or_default();
        (self.cb().set_connection_status)(cstr.as_ptr());
    }

    pub fn update_rtt(&self, rtt_ms: u32, avg_ms: u32, seq: u32) {
        (self.cb().update_rtt)(rtt_ms, avg_ms, seq);
    }

    pub fn log(&self, line: &str) {
        let cstr = std::ffi::CString::new(line).unwrap_or_default();
        (self.cb().log)(cstr.as_ptr());
    }
}

/// Main entry point called from C++ after WiFi and display are initialized.
/// This function never returns — it runs the node main loop forever.
///
/// # Safety
/// `config` and `callbacks` must be valid pointers that remain valid for the
/// lifetime of the program.
#[no_mangle]
pub unsafe extern "C" fn chitin_node_run(
    config: *const NodeConfig,
    callbacks: *const UiCallbacks,
) -> ! {
    let config = &*config;
    let ui = UiHandle::new(callbacks);

    ui.log("Rust node started");

    let ip = config.ip_str().to_string();
    let port = config.port;
    let ping_interval_ms = config.ping_interval_ms;

    node::run(&ip, port, ping_interval_ms, &ui);
}
