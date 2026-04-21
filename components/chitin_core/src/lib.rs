pub mod ffi;
pub mod node;
pub mod tcp_transport;
pub mod yamux_session;
pub mod yamux_stream;
#[cfg(feature = "audio")]
pub mod audio_capture;

use esp_idf_sys as _;

const CONCENTRATOR_HOST: &str = "backend.chitin.sh";
const CONCENTRATOR_PORT: u16 = 51820;
const PING_INTERVAL_MS: u32 = 10_000;

#[no_mangle]
extern "C" fn main() {
    unsafe {
        let ret = esp_idf_sys::nvs_flash_init();
        if ret == esp_idf_sys::ESP_ERR_NVS_NO_FREE_PAGES
            || ret == esp_idf_sys::ESP_ERR_NVS_NEW_VERSION_FOUND
        {
            esp_idf_sys::nvs_flash_erase();
            esp_idf_sys::nvs_flash_init();
        }
    }

    unsafe { ffi::ui_init(); }
    let ui = ffi::UiHandle::new();
    ui.set_wifi_status("Disconnected");

    unsafe { ffi::wifi_station_init(); }
    ui.set_wifi_status("Connected");

    #[cfg(feature = "audio")]
    {
        if audio_capture::init() {
            ui.log("Mic ready");
        } else {
            ui.log("Mic init failed");
        }
    }
    #[cfg(not(feature = "audio"))]
    ui.log("Audio disabled (build)");

    node::run(CONCENTRATOR_HOST, CONCENTRATOR_PORT, PING_INTERVAL_MS, &ui);
}
