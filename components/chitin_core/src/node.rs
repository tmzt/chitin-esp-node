use network_transport::{
    Frame, NodeMsg, endpoint, SVC_NODE, NODE_CONC,
};
#[cfg(feature = "audio")]
use network_transport::{SVC_ASR, audio_frame_payload};

use crate::ffi::UiHandle;
use crate::yamux_stream::{StreamError, YamuxStream};

// ── Static JSON — no allocation ──────────────────────────────────────────
const PING_JSON: &str = r#"{"type":"Ping"}"#;
#[cfg(feature = "audio")]
const RESOLVE_ASR_JSON: &str = r#"{"type":"ResolveService","service":10}"#;

// ── Scheduler constants ──────────────────────────────────────────────────
/// Re-request ASR resolution at this cadence until the conc answers.
#[cfg(feature = "audio")]
const RESOLVE_RETRY_MS: u32 = 3_000;

/// Button must be continuously held this long before recording starts.
/// Deliberately high to gate out flaky touch bursts while we iterate on
/// the button path; lower when the input layer is trusted.
#[cfg(feature = "audio")]
const HOLD_RECORD_TRIGGER_MS: u32 = 10_000;

#[cfg(feature = "audio")]
const MAX_REC_SAMPLES: usize = 80_000; // 5 s @ 16 kHz

// ── NodeState ────────────────────────────────────────────────────────────

struct NodeState {
    node_id: u8,
    ping_seq: u32,
    ping_interval_ms: u32,

    #[cfg(feature = "audio")]
    asr: AsrTarget,
}

#[cfg(feature = "audio")]
#[derive(Default)]
struct AsrTarget {
    node_id: Option<u8>,
    endpoint: Option<u16>,
    last_resolve_ms: u32, // 0 = never
}

#[cfg(feature = "audio")]
impl AsrTarget {
    fn is_resolved(&self) -> bool { self.endpoint.is_some() }
}

// ── Entry point ──────────────────────────────────────────────────────────

pub fn run(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> ! {
    let mut backoff_ms: u32 = 1000;

    loop {
        ui.set_connection_status("Connecting...");
        ui.log(&format!("→ {}:{}", host, port));

        if let Err(e) = try_session(host, port, ping_interval_ms, ui) {
            ui.log(&format!("{}", e));
        } else {
            backoff_ms = 1000;
        }

        let wait_s = backoff_ms / 1000;
        ui.set_connection_status(&format!("Retry {}s", wait_s));
        sleep_ms(backoff_ms);
        backoff_ms = (backoff_ms * 2).min(30_000);
    }
}

fn try_session(host: &str, port: u16, ping_interval_ms: u32, ui: &UiHandle) -> Result<(), String> {
    let conn = crate::tcp_transport::TcpConnection::connect(host, port)
        .map_err(|e| format!("TCP: {e}"))?;
    ui.set_connection_status("Connected");

    let (_session, mut stream, conn_state) = crate::yamux_session::YamuxSession::new(conn)
        .map_err(|e| format!("Yamux: {e}"))?;

    // Register — static string, no allocation.
    let reg = r#"{"type":"Register","label":"esp-box-3","roles":0,"entries":[]}"#;
    stream.send_frame(&Frame::jsonl(
        endpoint(0, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        reg,
    )).map_err(|e| format!("Reg: {e}"))?;
    ui.log("Registered");

    let mut state = NodeState {
        node_id: 0,
        ping_seq: 0,
        ping_interval_ms,
        #[cfg(feature = "audio")]
        asr: AsrTarget::default(),
    };

    message_loop(&mut stream, &mut state, &conn_state, ui)
}

// ── Main loop ────────────────────────────────────────────────────────────

fn message_loop(
    stream: &mut YamuxStream,
    state: &mut NodeState,
    conn_state: &crate::yamux_session::SharedConnState,
    ui: &UiHandle,
) -> Result<(), String> {
    use crate::yamux_session::ConnState;

    let mut last_ping_ms: u32 = 0;
    #[cfg(feature = "audio")]
    let mut talk = TalkMachine::new();

    loop {
        if ConnState::from_u32(conn_state.load(std::sync::atomic::Ordering::SeqCst))
            != ConnState::Active
        {
            ui.set_connection_status("Disconnected");
            return Err("connection lost".into());
        }

        let now = now_ms();

        send_ping_if_due(stream, state, &mut last_ping_ms, now);

        #[cfg(feature = "audio")]
        resolve_asr_if_due(stream, state, now);

        #[cfg(feature = "audio")]
        match talk.tick(ui, now) {
            TalkAction::Finished(samples) => send_audio(stream, state, ui, &samples),
            TalkAction::None => {}
        }

        match stream.recv_frame() {
            Ok(frame) => dispatch_frame(&frame, state, ui),
            Err(StreamError::IoError(ref e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(format!("recv: {e}")),
        }
    }
}

// ── Scheduler helpers ────────────────────────────────────────────────────

fn send_ping_if_due(
    stream: &mut YamuxStream,
    state: &mut NodeState,
    last_ping_ms: &mut u32,
    now: u32,
) {
    if state.node_id == 0 { return; }
    if now.wrapping_sub(*last_ping_ms) < state.ping_interval_ms { return; }

    state.ping_seq += 1;
    let _ = stream.send_frame(&Frame::jsonl(
        endpoint(state.node_id, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        PING_JSON,
    ));
    *last_ping_ms = now;
}

#[cfg(feature = "audio")]
fn resolve_asr_if_due(stream: &mut YamuxStream, state: &mut NodeState, now: u32) {
    if state.node_id == 0 { return; }
    if state.asr.is_resolved() { return; }
    if state.asr.last_resolve_ms != 0
        && now.wrapping_sub(state.asr.last_resolve_ms) < RESOLVE_RETRY_MS
    {
        return;
    }

    let _ = stream.send_frame(&Frame::jsonl(
        endpoint(state.node_id, SVC_NODE),
        endpoint(NODE_CONC, SVC_NODE),
        RESOLVE_ASR_JSON,
    ));
    state.asr.last_resolve_ms = now;
}

// ── Audio / push-to-talk state machine ───────────────────────────────────

#[cfg(feature = "audio")]
enum TalkAction {
    None,
    Finished(Vec<i16>),
}

#[cfg(feature = "audio")]
struct TalkMachine {
    press_start_ms: Option<u32>,
    recording: bool,
    buf: Vec<i16>,
    last_muted: bool,
    /// Last whole-second mark we've surfaced during the hold window,
    /// so we only re-log/redraw when the countdown digit changes.
    last_hold_shown_s: u32,
}

#[cfg(feature = "audio")]
impl TalkMachine {
    fn new() -> Self {
        Self {
            press_start_ms: None,
            recording: false,
            buf: Vec::with_capacity(MAX_REC_SAMPLES),
            last_muted: false,
            last_hold_shown_s: 0,
        }
    }

    fn tick(&mut self, ui: &UiHandle, now: u32) -> TalkAction {
        let muted = crate::audio_capture::is_muted();
        if muted != self.last_muted {
            ui.set_mic_state(if muted {
                crate::ffi::MicState::Muted
            } else {
                crate::ffi::MicState::Idle
            });
            self.last_muted = muted;
        }
        if muted {
            // Mute overrides anything else; release any in-progress state.
            if self.press_start_ms.is_some() || self.recording {
                self.reset(ui);
            }
            return TalkAction::None;
        }

        let pressed = crate::audio_capture::button_pressed() || ui.talk_pressed();

        match self.press_start_ms {
            None if pressed => {
                // Rising edge — start counting the hold.
                self.press_start_ms = Some(now);
                self.last_hold_shown_s = 0;
                ui.log("talk: press");
                ui.set_asr_text(&format!("hold {}s to record…", HOLD_RECORD_TRIGGER_MS / 1000));
                TalkAction::None
            }
            Some(start) if pressed && !self.recording => {
                // Still holding, not yet recording — check trigger threshold.
                let held_ms = now.wrapping_sub(start);
                // Surface a countdown once per second so the hold is visible.
                let held_s = held_ms / 1000;
                if held_s != self.last_hold_shown_s {
                    self.last_hold_shown_s = held_s;
                    let remain = (HOLD_RECORD_TRIGGER_MS / 1000).saturating_sub(held_s);
                    if remain > 0 {
                        ui.set_asr_text(&format!("hold {}s…", remain));
                    }
                }
                if held_ms >= HOLD_RECORD_TRIGGER_MS {
                    self.start_recording(ui);
                }
                TalkAction::None
            }
            Some(_) if pressed && self.recording => {
                // Recording — capture a chunk and update RMS.
                self.capture_chunk(ui);
                TalkAction::None
            }
            Some(_) if !pressed && self.recording => {
                // Released while recording — finalize.
                let samples = std::mem::take(&mut self.buf);
                ui.log(&format!("talk: release ({} samples)", samples.len()));
                ui.set_asr_text("sending…");
                self.reset(ui);
                TalkAction::Finished(samples)
            }
            Some(_) if !pressed && !self.recording => {
                // Released before hitting threshold — nothing to send.
                ui.log("talk: released before trigger");
                ui.set_asr_text("");
                self.reset(ui);
                TalkAction::None
            }
            _ => TalkAction::None,
        }
    }

    fn start_recording(&mut self, ui: &UiHandle) {
        self.recording = true;
        self.buf.clear();
        ui.set_mic_state(crate::ffi::MicState::Listening);
        ui.log(&format!("hold {}s → recording", HOLD_RECORD_TRIGGER_MS / 1000));
        ui.set_asr_text("recording…");
    }

    fn capture_chunk(&mut self, ui: &UiHandle) {
        if self.buf.len() + 320 > MAX_REC_SAMPLES {
            return; // ring-buffer full — just stop appending until release
        }
        let mut chunk = [0i16; 320];
        if !crate::audio_capture::read_raw(&mut chunk) {
            return;
        }
        self.buf.extend_from_slice(&chunk);
        let sum_sq: f32 = chunk.iter().map(|&s| {
            let f = s as f32 / 32768.0;
            f * f
        }).sum();
        let rms = (sum_sq / 320.0).sqrt();
        let elapsed = self.buf.len() as f32 / 16_000.0;
        ui.set_rms(rms, elapsed);
    }

    fn reset(&mut self, ui: &UiHandle) {
        self.press_start_ms = None;
        self.recording = false;
        self.buf.clear();
        ui.set_mic_state(if self.last_muted {
            crate::ffi::MicState::Muted
        } else {
            crate::ffi::MicState::Idle
        });
        ui.set_rms(0.0, 0.0);
    }
}

#[cfg(feature = "audio")]
fn send_audio(
    stream: &mut YamuxStream,
    state: &mut NodeState,
    ui: &UiHandle,
    samples_i16: &[i16],
) {
    let duration = samples_i16.len() as f32 / 16_000.0;
    if duration < 0.3 {
        ui.log("Too short");
        return;
    }

    let (asr_node, asr_ep) = match (state.asr.node_id, state.asr.endpoint) {
        (Some(n), Some(ep)) => (n, ep),
        _ => {
            ui.log("Record ok, no ASR");
            // Force a re-resolve on the next loop tick.
            state.asr.last_resolve_ms = 0;
            return;
        }
    };
    let _ = asr_node; // already included in asr_ep

    ui.log(&format!("{:.1}s {} samples", duration, samples_i16.len()));

    let samples_f32: Vec<f32> = samples_i16
        .iter()
        .map(|&s| s as f32 / 32768.0)
        .collect();
    let payload = audio_frame_payload(16_000, &samples_f32);
    let payload_len = payload.len();
    drop(samples_f32);
    ui.log(&format!("PCMf {} bytes → {:#06x}", payload_len, asr_ep));

    let from_ep = endpoint(state.node_id, SVC_ASR);
    let frame = Frame::raw(from_ep, asr_ep, payload);
    match stream.send_frame(&frame) {
        Ok(()) => ui.log("Sent, waiting..."),
        Err(e) => ui.log(&format!("Send err: {e}")),
    }
}

// ── Inbound dispatch ─────────────────────────────────────────────────────

fn dispatch_frame(frame: &Frame, state: &mut NodeState, ui: &UiHandle) {
    if frame.format() != 0 {
        return; // only JSONL control / feedback frames land here today
    }
    let payload = std::str::from_utf8(&frame.payload).unwrap_or("");

    if let Ok(msg) = serde_json::from_str::<NodeMsg>(payload) {
        dispatch_node_msg(msg, state, ui);
        return;
    }

    // Not a NodeMsg — fall through to ASR / SVC_FEEDBACK JSON shapes.
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) {
        match json["type"].as_str() {
            Some("Result") => ui.set_result(json["text"].as_str().unwrap_or("")),
            Some("AsrResult") => ui.set_asr_text(json["text"].as_str().unwrap_or("")),
            Some("InferResult") => ui.set_infer_text(json["text"].as_str().unwrap_or("")),
            Some("Error") => ui.log(&format!("err: {}", json["text"].as_str().unwrap_or("?"))),
            _ => {}
        }
    }
}

fn dispatch_node_msg(msg: NodeMsg, state: &mut NodeState, ui: &UiHandle) {
    match msg {
        NodeMsg::NodeAssigned { node_id } => {
            state.node_id = node_id;
            ui.log(&format!("Node #{}", node_id));
        }
        #[cfg(feature = "audio")]
        NodeMsg::ServiceResolved { service: _, node_id, endpoint } => {
            state.asr.node_id = Some(node_id);
            state.asr.endpoint = Some(endpoint);
            ui.log(&format!("ASR → node {}", node_id));
            ui.set_connection_status("Connected | ASR");
        }
        #[cfg(feature = "audio")]
        NodeMsg::ServiceNotFound { .. } => {
            ui.log("No ASR service");
            state.asr.last_resolve_ms = 0; // retry sooner
        }
        _ => {}
    }
}

// ── Utilities ────────────────────────────────────────────────────────────

fn now_ms() -> u32 {
    unsafe { (esp_idf_sys::esp_timer_get_time() / 1000) as u32 }
}

fn sleep_ms(ms: u32) {
    unsafe {
        let ticks = ms / (1000 / esp_idf_sys::configTICK_RATE_HZ as u32);
        esp_idf_sys::vTaskDelay(ticks);
    }
}
