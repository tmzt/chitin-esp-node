use network_transport::{
    Frame, NodeMsg, endpoint, SVC_NODE, SVC_ASR, NODE_CONC,
    audio_frame_payload,
};

use crate::ffi::UiHandle;
use crate::yamux_stream::YamuxStream;

/// Node state tracked across the message loop.
struct NodeState {
    node_id: u8,
    asr_node: Option<u8>,
    asr_endpoint: Option<u16>,
    ping_seq: u32,
    ping_interval_ms: u32,
}

pub fn run(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> ! {
    let mut backoff_ms: u32 = 1000;

    loop {
        ui.set_connection_status("Connecting...");
        ui.log(&format!("→ {}:{}", host, port));

        if let Err(e) = try_session(host, port, ping_interval_ms, ui) {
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

fn try_session(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> Result<(), String> {
    let conn = crate::tcp_transport::TcpConnection::connect(host, port)
        .map_err(|e| format!("TCP: {e}"))?;
    ui.set_connection_status("Connected");

    let (_session, mut stream) = crate::yamux_session::YamuxSession::new(conn)
        .map_err(|e| format!("Yamux: {e}"))?;

    // Register with concentrator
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
    )).map_err(|e| format!("Reg: {e}"))?;
    ui.log("Registered");

    // Main message loop on stream 0
    let mut state = NodeState {
        node_id: 0,
        asr_node: None,
        asr_endpoint: None,
        ping_seq: 0,
        ping_interval_ms,
    };

    message_loop(&mut stream, &mut state, ui)
}

/// Single dispatch loop for all SVC_NODE messages.
/// Handles: NodeAssigned, ServiceResolved, Pong, NodeList, etc.
/// Also sends periodic pings and manages ASR resolve + voice capture.
fn message_loop(stream: &mut YamuxStream, state: &mut NodeState, ui: &UiHandle) -> Result<(), String> {
    let mut last_ping_ms: u32 = 0;
    let mut asr_resolved = false;
    let mut voice_active = false;

    loop {
        unsafe { esp_idf_sys::esp_task_wdt_reset(); }

        let now = now_ms();

        // Send periodic ping
        if state.node_id != 0 && now.wrapping_sub(last_ping_ms) >= state.ping_interval_ms {
            state.ping_seq += 1;
            let ping_json = serde_json::to_string(&NodeMsg::Ping)
                .unwrap_or_else(|_| r#"{"type":"Ping"}"#.to_string());
            let _ = stream.send_frame(&Frame::jsonl(
                endpoint(state.node_id, SVC_NODE),
                endpoint(NODE_CONC, SVC_NODE),
                &ping_json,
            ));
            last_ping_ms = now;
        }

        // Request ASR resolve once we have a node_id
        if state.node_id != 0 && !asr_resolved {
            let req = serde_json::json!({
                "type": "ResolveService",
                "service": SVC_ASR,
            }).to_string();
            let _ = stream.send_frame(&Frame::jsonl(
                endpoint(state.node_id, SVC_NODE),
                endpoint(NODE_CONC, SVC_NODE),
                &req,
            ));
            asr_resolved = true;
        }

        // If ASR is resolved and mic is ready, capture and send
        if let (Some(_asr_node), Some(asr_ep)) = (state.asr_node, state.asr_endpoint) {
            if !voice_active {
                voice_active = true;
                ui.log("Voice ready");
            }

            // Check for audio — non-blocking (just read one chunk for RMS display)
            if let Some((_, rms)) = crate::audio_capture::read_chunk() {
                ui.set_rms(rms);

                // TODO: Full VAD + utterance capture runs here
                // For now just show RMS — utterance capture needs a separate task
                // to avoid blocking the message receive loop
            }
        }

        // Receive next frame (non-blocking — may return timeout/wouldblock)
        match stream.recv_frame() {
            Ok(frame) => {
                dispatch_frame(&frame, stream, state, ui);
            }
            Err(crate::yamux_stream::StreamError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                // No data — continue loop (non-blocking)
                continue;
            }
            Err(e) => {
                return Err(format!("recv: {e}"));
            }
        }
    }
}

/// Dispatch a received frame by type.
fn dispatch_frame(frame: &Frame, stream: &mut YamuxStream, state: &mut NodeState, ui: &UiHandle) {
    // JSONL frames on SVC_NODE
    if frame.format() == 0 {
        let payload = std::str::from_utf8(&frame.payload).unwrap_or("");
        match serde_json::from_str::<NodeMsg>(payload) {
            Ok(NodeMsg::NodeAssigned { node_id }) => {
                state.node_id = node_id;
                ui.log(&format!("Node #{}", node_id));
            }
            Ok(NodeMsg::ServiceResolved { service, node_id, endpoint }) => {
                if service == SVC_ASR {
                    state.asr_node = Some(node_id);
                    state.asr_endpoint = Some(endpoint);
                    ui.log(&format!("ASR → node {} ep {:#06x}", node_id, endpoint));
                }
            }
            Ok(NodeMsg::ServiceNotFound { service }) => {
                if service == SVC_ASR {
                    ui.log("No ASR service");
                }
            }
            Ok(NodeMsg::Pong) => {
                // Silent — no UI spam
            }
            Ok(NodeMsg::NodeList { .. }) => {
                // Received peer list — could update local cache
            }
            Ok(msg) => {
                log::debug!("[node] unhandled: {:?}", msg);
            }
            Err(_) => {
                // Try parsing as ASR response
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) {
                    let msg_type = json["type"].as_str().unwrap_or("");
                    if msg_type == "Result" {
                        let text = json["text"].as_str().unwrap_or("");
                        ui.set_result(text);
                    } else if msg_type == "Error" {
                        let text = json["text"].as_str().unwrap_or("");
                        ui.log(&format!("ASR err: {}", text));
                    }
                }
            }
        }
    }
}

fn now_ms() -> u32 {
    unsafe { (esp_idf_sys::esp_timer_get_time() / 1000) as u32 }
}
