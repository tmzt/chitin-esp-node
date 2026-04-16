pub mod ffi;
pub mod node;
pub mod ping_pong;
pub mod tcp_transport;
pub mod yamux_session;
pub mod yamux_stream;
pub mod audio_capture;
pub mod asr_client;

use esp_idf_sys as _;

const CONCENTRATOR_HOST: &str = "backend.chitin.sh";
const CONCENTRATOR_PORT: u16 = 51820;
const PING_INTERVAL_MS: u32 = 10_000;

#[no_mangle]
extern "C" fn main() {
    // NVS init
    unsafe {
        let ret = esp_idf_sys::nvs_flash_init();
        if ret == esp_idf_sys::ESP_ERR_NVS_NO_FREE_PAGES
            || ret == esp_idf_sys::ESP_ERR_NVS_NEW_VERSION_FOUND
        {
            esp_idf_sys::nvs_flash_erase();
            esp_idf_sys::nvs_flash_init();
        }
    }

    // Display + WiFi
    unsafe { ffi::ui_init(); }
    let ui = ffi::UiHandle::new();
    ui.set_wifi_status("Disconnected");

    unsafe { ffi::wifi_station_init(); }
    ui.set_wifi_status("Connected");

    // Init microphone
    if audio_capture::init() {
        ui.log("Mic ready");
    } else {
        ui.log("Mic init failed!");
    }

    // Node main loop
    node::run(CONCENTRATOR_HOST, CONCENTRATOR_PORT, PING_INTERVAL_MS, &ui);
}
