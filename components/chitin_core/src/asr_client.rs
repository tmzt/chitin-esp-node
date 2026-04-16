//! ASR client: sends audio frames to the ASR service, receives results.

use network_transport::{
    Frame, NodeMsg, audio_frame_payload,
    endpoint, SVC_NODE, SVC_ASR, NODE_CONC,
};
use crate::ffi::UiHandle;
use crate::yamux_stream::{StreamError, YamuxStream};

/// Resolve the ASR service endpoint via the concentrator.
/// Sends ResolveService, waits for ServiceResolved.
pub fn resolve_asr(stream: &mut YamuxStream, node_id: u8, ui: &UiHandle) -> Option<(u8, u16)> {
    let req = serde_json::json!({
        "type": "ResolveService",
        "service": SVC_ASR,
    }).to_string();

    let frame = Frame::jsonl(
        endpoint(node_id, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        &req,
    );

    if stream.send_frame(&frame).is_err() {
        ui.log("ResolveService send failed");
        return None;
    }

    match stream.recv_frame() {
        Ok(frame) => {
            let payload = std::str::from_utf8(&frame.payload).unwrap_or("");
            if let Ok(NodeMsg::ServiceResolved { service, node_id, endpoint }) = serde_json::from_str(payload) {
                ui.log(&format!("ASR: node {} ep {:#06x}", node_id, endpoint));
                Some((node_id, endpoint))
            } else if let Ok(NodeMsg::ServiceNotFound { service }) = serde_json::from_str(payload) {
                ui.log(&format!("ASR svc {} not found", service));
                None
            } else {
                ui.log(&format!("Resolve: {}", &payload[..payload.len().min(40)]));
                None
            }
        }
        Err(e) => {
            ui.log(&format!("Resolve recv: {e}"));
            None
        }
    }
}

/// Send an audio utterance to the ASR service and wait for the result.
/// Returns the pipeline result text, or None on error.
pub fn send_utterance(
    stream: &mut YamuxStream,
    from_ep: u16,
    asr_ep: u16,
    samples: &[f32],
    ui: &UiHandle,
) -> Option<String> {
    // Build PCMf binary frame
    let payload = audio_frame_payload(16000, samples);
    let frame = Frame::raw(from_ep, asr_ep, payload);

    ui.set_result("Listening...");

    if let Err(e) = stream.send_frame(&frame) {
        ui.log(&format!("Audio send: {e}"));
        return None;
    }

    ui.set_result("Processing...");

    // Wait for JSONL response
    match stream.recv_frame() {
        Ok(frame) => {
            let payload = std::str::from_utf8(&frame.payload).unwrap_or("");
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) {
                let msg_type = json["type"].as_str().unwrap_or("");
                let text = json["text"].as_str().unwrap_or("");
                match msg_type {
                    "Result" => {
                        ui.set_result(text);
                        Some(text.to_string())
                    }
                    "Error" => {
                        ui.log(&format!("ASR error: {}", text));
                        ui.set_result("");
                        None
                    }
                    _ => {
                        ui.log(&format!("ASR: {}", &payload[..payload.len().min(40)]));
                        None
                    }
                }
            } else {
                ui.log(&format!("ASR bad json"));
                None
            }
        }
        Err(e) => {
            ui.log(&format!("ASR recv: {e}"));
            None
        }
    }
}
