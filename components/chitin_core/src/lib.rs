pub mod ffi;
pub mod node;
pub mod ping_pong;
pub mod tcp_transport;
pub mod yamux_session;
pub mod yamux_stream;

use esp_idf_sys as _; // binstart: generates app_main → calls main()

// Concentrator connection defaults (override via sdkconfig)
const CONCENTRATOR_IP: &str = "backend.chitin.sh";
const CONCENTRATOR_PORT: u16 = 51820;
const PING_INTERVAL_MS: u32 = 10_000;

#[no_mangle]
extern "C" fn main() {
    // NVS init (required for WiFi credentials)
    unsafe {
        let ret = esp_idf_sys::nvs_flash_init();
        if ret == esp_idf_sys::ESP_ERR_NVS_NO_FREE_PAGES
            || ret == esp_idf_sys::ESP_ERR_NVS_NEW_VERSION_FOUND
        {
            esp_idf_sys::nvs_flash_erase();
            esp_idf_sys::nvs_flash_init();
        }
    }

    // Initialize BSP display and LVGL UI (C++)
    unsafe { ffi::ui_init(); }

    let ui = ffi::UiHandle::new();
    ui.set_wifi_status("Disconnected");

    // Connect to WiFi (C++, blocks until IP obtained)
    unsafe { ffi::wifi_station_init(); }
    ui.set_wifi_status("Connected");

    ui.log("Rust main: WiFi connected, starting node");

    // Node main loop — connects to concentrator, runs ping/pong, never returns
    node::run(CONCENTRATOR_IP, CONCENTRATOR_PORT, PING_INTERVAL_MS, &ui);
}
