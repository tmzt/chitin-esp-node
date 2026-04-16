use network_transport::{Frame, NodeMsg, endpoint, SVC_NODE, NODE_CONC};

use crate::ffi::UiHandle;

pub fn run(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> ! {
    let mut backoff_ms: u32 = 1000;

    loop {
        ui.set_connection_status("Connecting...");
        ui.log(&format!("→ {}:{}", host, port));

        if let Err(e) = try_connect(host, port, ping_interval_ms, ui) {
            ui.log(&format!("{}", e));
        }

        let wait_s = backoff_ms / 1000;
        ui.set_connection_status(&format!("Retry {}s", wait_s));

        unsafe {
            esp_idf_sys::esp_task_wdt_reset();
            let ticks = backoff_ms / (1000 / esp_idf_sys::configTICK_RATE_HZ as u32);
            esp_idf_sys::vTaskDelay(ticks);
        }

        backoff_ms = (backoff_ms * 2).min(30_000);
    }
}

fn try_connect(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> Result<(), String> {
    let conn = crate::tcp_transport::TcpConnection::connect(host, port)
        .map_err(|e| format!("TCP: {e}"))?;
    ui.set_connection_status("Connected");
    ui.log("TCP ok");

    let (_session, mut stream) = crate::yamux_session::YamuxSession::new(conn)
        .map_err(|e| format!("Yamux: {e}"))?;
    ui.log("Yamux ok");

    // Register with concentrator (first frame on stream 0)
    let reg = serde_json::json!({
        "type": "Register",
        "label": "esp-box-3",
        "roles": 0u64,
        "entries": []
    }).to_string();
    stream.send_frame(&Frame::jsonl(
        endpoint(0, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        &reg,
    )).map_err(|e| format!("Reg send: {e}"))?;
    ui.log("Registered");

    // Wait for NodeAssigned
    let frame = stream.recv_frame().map_err(|e| format!("Assign: {e}"))?;
    let payload = std::str::from_utf8(&frame.payload).unwrap_or("");
    let node_id = match serde_json::from_str::<NodeMsg>(payload) {
        Ok(NodeMsg::NodeAssigned { node_id }) => node_id,
        _ => return Err(format!("Bad assign: {}", &payload[..payload.len().min(40)])),
    };
    ui.log(&format!("Node #{}", node_id));

    // Ping/pong loop
    let mut handler = crate::ping_pong::PingPongHandler::new(ping_interval_ms, 5000);
    handler.set_node_id(node_id);
    handler.run(&mut stream, ui).map_err(|e| format!("{e}"))
}
