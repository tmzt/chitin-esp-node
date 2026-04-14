use crate::ffi::UiHandle;

/// Run the node main loop. This function never returns.
///
/// It connects to the concentrator, establishes a yamux session,
/// runs ping/pong, and reconnects with exponential backoff on failure.
pub fn run(ip: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> ! {
    let mut backoff_ms: u32 = 1000;

    loop {
        ui.set_connection_status("Connecting...");
        ui.log(&format!("Connecting to {}:{}...", ip, port));

        match crate::tcp_transport::TcpConnection::connect(ip, port) {
            Ok(conn) => {
                backoff_ms = 1000; // reset on success
                ui.set_connection_status("Connected");
                ui.log("TCP connected");

                match crate::yamux_session::YamuxSession::new(conn) {
                    Ok(mut session) => {
                        match session.open_stream() {
                            Ok(mut stream) => {
                                let mut handler = crate::ping_pong::PingPongHandler::new(
                                    ping_interval_ms,
                                    5000,
                                );
                                if let Err(e) = handler.run(&mut stream, ui) {
                                    ui.log(&format!("Session error: {}", e));
                                }
                            }
                            Err(e) => {
                                ui.log(&format!("Stream open error: {}", e));
                            }
                        }
                    }
                    Err(e) => {
                        ui.log(&format!("Yamux init error: {}", e));
                    }
                }
            }
            Err(e) => {
                ui.log(&format!("Connect failed: {}", e));
            }
        }

        // Reconnect with exponential backoff
        let wait_secs = backoff_ms / 1000;
        ui.set_connection_status(&format!("Reconnecting in {}s", wait_secs));
        ui.log(&format!("Waiting {}ms before reconnect", backoff_ms));

        // Sleep using FreeRTOS vTaskDelay via esp-idf-sys.
        // Feed the watchdog before sleeping to avoid reset during long backoff.
        unsafe {
            esp_idf_sys::esp_task_wdt_reset();
            let ticks = backoff_ms / (1000 / esp_idf_sys::configTICK_RATE_HZ as u32);
            esp_idf_sys::vTaskDelay(ticks);
        }

        backoff_ms = (backoff_ms * 2).min(30_000);
    }
}
