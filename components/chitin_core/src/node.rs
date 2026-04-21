use network_transport::{
    Frame, NodeMsg, endpoint, SVC_NODE, NODE_CONC,
};
#[cfg(feature = "audio")]
use network_transport::{SVC_ASR, audio_frame_payload};

use crate::ffi::UiHandle;
use crate::yamux_stream::YamuxStream;

// Static JSON strings — no allocation
const PING_JSON: &str = r#"{"type":"Ping"}"#;
#[cfg(feature = "audio")]
const RESOLVE_ASR_JSON: &str = r#"{"type":"ResolveService","service":10}"#;

struct NodeState {
    node_id: u8,
    #[cfg(feature = "audio")]
    asr_node: Option<u8>,
    #[cfg(feature = "audio")]
    asr_endpoint: Option<u16>,
    #[cfg(feature = "audio")]
    asr_resolved: bool,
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
        } else {
            backoff_ms = 1000; // reset on clean disconnect
        }

        let wait_s = backoff_ms / 1000;
        ui.set_connection_status(&format!("Retry {}s", wait_s));

        unsafe {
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

    let (_session, mut stream, conn_state) = crate::yamux_session::YamuxSession::new(conn)
        .map_err(|e| format!("Yamux: {e}"))?;

    // Register — static string, no allocation
    let reg = r#"{"type":"Register","label":"esp-box-3","roles":0,"entries":[]}"#;
    stream.send_frame(&Frame::jsonl(
        endpoint(0, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        reg,
    )).map_err(|e| format!("Reg: {e}"))?;
    ui.log("Registered");

    let mut state = NodeState {
        node_id: 0,
        #[cfg(feature = "audio")]
        asr_node: None,
        #[cfg(feature = "audio")]
        asr_endpoint: None,
        #[cfg(feature = "audio")]
        asr_resolved: false,
        ping_seq: 0,
        ping_interval_ms,
    };

    message_loop(&mut stream, &mut state, &conn_state, ui)
}

fn message_loop(
    stream: &mut YamuxStream,
    state: &mut NodeState,
    conn_state: &crate::yamux_session::SharedConnState,
    ui: &UiHandle,
) -> Result<(), String> {
    use crate::yamux_session::ConnState;
    let mut last_ping_ms: u32 = 0;

    // Pre-allocate audio capture buffer (reused each recording).
    // Feature-gated: ~160 KB heap; skipped on boards without a codec.
    #[cfg(feature = "audio")]
    let mut voice_active = false;
    #[cfg(feature = "audio")]
    const MAX_SAMPLES: usize = 80000; // 5 seconds
    #[cfg(feature = "audio")]
    let mut i16_buf = vec![0i16; MAX_SAMPLES];
    #[cfg(feature = "audio")]
    let mut i16_len: usize = 0;

    loop {
        // Check if poller detected connection death
        if ConnState::from_u32(conn_state.load(std::sync::atomic::Ordering::SeqCst)) != ConnState::Active {
            ui.set_connection_status("Disconnected");
            return Err("connection lost".into());
        }

        let now = now_ms();

        // Periodic ping — static JSON, no alloc
        if state.node_id != 0 && now.wrapping_sub(last_ping_ms) >= state.ping_interval_ms {
            state.ping_seq += 1;
            let _ = stream.send_frame(&Frame::jsonl(
                endpoint(state.node_id, SVC_NODE),
                endpoint(NODE_CONC, SVC_NODE),
                PING_JSON,
            ));
            last_ping_ms = now;
        }

        // Resolve ASR — retry if not yet resolved (audio builds only)
        #[cfg(feature = "audio")]
        if state.node_id != 0 && !state.asr_resolved {
            let _ = stream.send_frame(&Frame::jsonl(
                endpoint(state.node_id, SVC_NODE),
                endpoint(NODE_CONC, SVC_NODE),
                RESOLVE_ASR_JSON,
            ));
            state.asr_resolved = true;
        }

        // Push-to-talk capture + ASR send — only when built with "audio"
        #[cfg(feature = "audio")]
        {
            if crate::audio_capture::is_muted() {
                ui.set_mic_state(crate::ffi::MicState::Muted);
            }

            let talk = crate::audio_capture::button_pressed() || ui.talk_pressed();
            if talk && !crate::audio_capture::is_muted() {
                ui.set_mic_state(crate::ffi::MicState::Listening);
                ui.set_result("Listening...");

                i16_len = 0;
                let mut chunk = [0i16; 320];
                let still_held = || crate::audio_capture::button_pressed() || ui.talk_pressed();
                while still_held() && i16_len + 320 <= MAX_SAMPLES {
                    if crate::audio_capture::read_raw(&mut chunk) {
                        i16_buf[i16_len..i16_len + 320].copy_from_slice(&chunk);
                        i16_len += 320;
                        let rms = (chunk.iter().map(|&s| {
                            let f = s as f32 / 32768.0;
                            f * f
                        }).sum::<f32>() / 320.0).sqrt();
                        let elapsed = i16_len as f32 / 16000.0;
                        ui.set_rms(rms, elapsed);
                    }
                    unsafe { esp_idf_sys::vTaskDelay(1); }
                }

                ui.set_mic_state(crate::ffi::MicState::Idle);
                ui.set_rms(0.0, 0.0);

                let duration = i16_len as f32 / 16000.0;
                if duration > 0.3 {
                    if let (Some(_asr_node), Some(asr_ep)) = (state.asr_node, state.asr_endpoint) {
                        if !voice_active {
                            voice_active = true;
                            ui.log("Voice ready");
                        }
                        ui.set_result("Processing...");
                        ui.log(&format!("{:.1}s {} samples", duration, i16_len));

                        let samples: Vec<f32> = i16_buf[..i16_len]
                            .iter()
                            .map(|&s| s as f32 / 32768.0)
                            .collect();
                        ui.log(&format!("f32 conv ok ({})", samples.len()));

                        let payload = audio_frame_payload(16000, &samples);
                        let payload_len = payload.len();
                        drop(samples);
                        ui.log(&format!("PCMf {} bytes", payload_len));

                        let from_ep = endpoint(state.node_id, SVC_ASR);
                        let frame = Frame::raw(from_ep, asr_ep, payload);
                        ui.log(&format!("Frame → ep {:#06x}", asr_ep));

                        match stream.send_frame(&frame) {
                            Ok(()) => ui.log("Sent ok, waiting..."),
                            Err(e) => {
                                ui.log(&format!("Send err: {e}"));
                                ui.set_result("");
                            }
                        }
                    } else {
                        ui.set_result("No ASR service");
                        ui.log("Record ok, no ASR");
                        // Retry resolve
                        state.asr_resolved = false;
                    }
                } else {
                    ui.log("Too short");
                    ui.set_result("");
                }
            }
        }

        // Receive — may return WouldBlock (non-blocking)
        match stream.recv_frame() {
            Ok(frame) => {
                dispatch_frame(&frame, state, ui);
            }
            Err(crate::yamux_stream::StreamError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                continue;
            }
            Err(e) => {
                return Err(format!("recv: {e}"));
            }
        }
    }
}

fn dispatch_frame(frame: &Frame, state: &mut NodeState, ui: &UiHandle) {
    if frame.format() == 0 {
        let payload = std::str::from_utf8(&frame.payload).unwrap_or("");
        match serde_json::from_str::<NodeMsg>(payload) {
            Ok(NodeMsg::NodeAssigned { node_id }) => {
                state.node_id = node_id;
                ui.log(&format!("Node #{}", node_id));
            }
            #[cfg(feature = "audio")]
            Ok(NodeMsg::ServiceResolved { service: _, node_id, endpoint }) => {
                state.asr_node = Some(node_id);
                state.asr_endpoint = Some(endpoint);
                ui.log(&format!("ASR → node {}", node_id));
                ui.set_connection_status("Connected | ASR");
            }
            #[cfg(feature = "audio")]
            Ok(NodeMsg::ServiceNotFound { .. }) => {
                ui.log("No ASR service");
                state.asr_resolved = false; // retry later
            }
            Ok(NodeMsg::Pong) | Ok(NodeMsg::NodeList { .. }) => {}
            Ok(_) => {}
            Err(_) => {
                // Try as ASR / SVC_FEEDBACK response
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) {
                    match json["type"].as_str() {
                        Some("Result") => {
                            // Legacy asr_engine standalone — keep for back-compat
                            ui.set_result(json["text"].as_str().unwrap_or(""));
                        }
                        Some("AsrResult") => {
                            // SVC_FEEDBACK partial: transcript of what was heard
                            ui.set_asr_text(json["text"].as_str().unwrap_or(""));
                        }
                        Some("InferResult") => {
                            // SVC_ASR reply after fast-thinker routing
                            ui.set_infer_text(json["text"].as_str().unwrap_or(""));
                        }
                        Some("Error") => {
                            ui.log(&format!("err: {}", json["text"].as_str().unwrap_or("?")));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn now_ms() -> u32 {
    unsafe { (esp_idf_sys::esp_timer_get_time() / 1000) as u32 }
}
