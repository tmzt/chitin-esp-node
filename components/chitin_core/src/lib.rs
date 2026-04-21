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
    // Very first line out of Rust — if this doesn't show up, nothing
    // downstream will either. UiHandle::log is just an ESP_LOGI wrapper,
    // safe before ui_init.
    let ui = ffi::UiHandle::new();
    ui.log("main entry");

    // Independent diagnostic thread — proves the Rust runtime is alive
    // regardless of what the main task is doing. If message_loop wedges
    // inside recv_frame, diag tick keeps firing on its own task.
    spawn_diag_thread();

    unsafe {
        let ret = esp_idf_sys::nvs_flash_init();
        if ret == esp_idf_sys::ESP_ERR_NVS_NO_FREE_PAGES
            || ret == esp_idf_sys::ESP_ERR_NVS_NEW_VERSION_FOUND
        {
            esp_idf_sys::nvs_flash_erase();
            esp_idf_sys::nvs_flash_init();
        }
    }
    ui.log("nvs ok");

    unsafe { ffi::ui_init(); }
    let ui = ffi::UiHandle::new();
    ui.log("ui_init ok");
    ui.set_wifi_status("Disconnected");

    unsafe { ffi::wifi_station_init(); }
    ui.log("wifi ok");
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

    ui.log("node::run →");
    node::run(CONCENTRATOR_HOST, CONCENTRATOR_PORT, PING_INTERVAL_MS, &ui);
}

fn spawn_diag_thread() {
    std::thread::Builder::new()
        .name("rs_diag".into())
        .stack_size(4096)
        .spawn(|| {
            let ui = ffi::UiHandle::new();
            let mut n: u32 = 0;
            loop {
                n = n.wrapping_add(1);
                ui.log(&format!("diag {}", n));
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        })
        .ok();
}
