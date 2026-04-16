use std::fmt;

use network_transport::{Frame, NodeMsg, endpoint, SVC_NODE, NODE_RESOLVE};

use crate::ffi::UiHandle;
use crate::yamux_stream::{StreamError, YamuxStream};

#[derive(Debug)]
pub enum PingError {
    StreamError(StreamError),
    Timeout,
    Shutdown,
}

impl fmt::Display for PingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PingError::StreamError(e) => write!(f, "ping/pong stream error: {}", e),
            PingError::Timeout => write!(f, "pong timeout"),
            PingError::Shutdown => write!(f, "shutdown requested"),
        }
    }
}

impl std::error::Error for PingError {}

impl From<StreamError> for PingError {
    fn from(e: StreamError) -> Self {
        PingError::StreamError(e)
    }
}

/// Handles the ping/pong heartbeat protocol over the mesh.
///
/// Sends NodeMsg::Ping as JSONL to SVC_NODE on the concentrator.
/// The concentrator responds with NodeMsg::Pong.
pub struct PingPongHandler {
    interval_ms: u32,
    _timeout_ms: u32,
    sequence: u32,
    node_id: u8,
    rtt_history: [u32; 10],
    rtt_count: usize,
}

impl PingPongHandler {
    pub fn new(ping_interval_ms: u32, timeout_ms: u32) -> Self {
        PingPongHandler {
            interval_ms: ping_interval_ms,
            _timeout_ms: timeout_ms,
            sequence: 0,
            node_id: 0,
            rtt_history: [0; 10],
            rtt_count: 0,
        }
    }

    pub fn set_node_id(&mut self, id: u8) {
        self.node_id = id;
    }

    fn now_ms() -> u32 {
        unsafe { (esp_idf_sys::esp_timer_get_time() / 1000) as u32 }
    }

    fn record_rtt(&mut self, rtt_ms: u32) -> u32 {
        let idx = self.rtt_count % 10;
        self.rtt_history[idx] = rtt_ms;
        self.rtt_count += 1;
        let count = self.rtt_count.min(10);
        self.rtt_history[..count].iter().sum::<u32>() / count as u32
    }

    fn feed_watchdog() {
        unsafe { esp_idf_sys::esp_task_wdt_reset(); }
    }

    pub fn run(&mut self, stream: &mut YamuxStream, ui: &UiHandle) -> Result<(), PingError> {
        unsafe { esp_idf_sys::esp_task_wdt_add(std::ptr::null_mut()); }
        let result = self.run_inner(stream, ui);
        unsafe { esp_idf_sys::esp_task_wdt_delete(std::ptr::null_mut()); }
        result
    }

    fn run_inner(&mut self, stream: &mut YamuxStream, ui: &UiHandle) -> Result<(), PingError> {
        let to = endpoint(NODE_RESOLVE, SVC_NODE);

        loop {
            Self::feed_watchdog();

            self.sequence += 1;
            let seq = self.sequence;
            let send_ts = Self::now_ms();

            let from = endpoint(self.node_id, SVC_NODE);
            let ping_json = serde_json::to_string(&NodeMsg::Ping)
                .unwrap_or_else(|_| r#"{"type":"Ping"}"#.to_string());
            let ping = Frame::jsonl(from, to, &ping_json);
            stream.send_frame(&ping)?;
            ui.log(&format!("Ping #{seq} sent"));

            match stream.recv_frame() {
                Ok(frame) => {
                    let payload_str = std::str::from_utf8(&frame.payload).unwrap_or("");
                    match serde_json::from_str::<NodeMsg>(payload_str) {
                        Ok(NodeMsg::Pong) => {
                            let rtt = Self::now_ms().wrapping_sub(send_ts);
                            let avg = self.record_rtt(rtt);
                            ui.update_rtt(rtt, avg, seq);
                            ui.log(&format!("Pong #{seq} RTT={rtt}ms (avg={avg}ms)"));
                        }
                        Ok(NodeMsg::NodeAssigned { node_id }) => {
                            self.set_node_id(node_id);
                            ui.log(&format!("Assigned node_id={node_id}"));
                            continue;
                        }
                        Ok(msg) => {
                            ui.log(&format!("Unexpected: {:?}", msg));
                            continue;
                        }
                        Err(_) => {
                            ui.log(&format!("Unparseable: {:?}", &payload_str[..payload_str.len().min(60)]));
                            continue;
                        }
                    }
                }
                Err(StreamError::IoError(ref e))
                    if e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::WouldBlock =>
                {
                    ui.set_connection_status("Timeout");
                    ui.log(&format!("Timeout on #{seq}"));
                    return Err(PingError::Timeout);
                }
                Err(e) => return Err(PingError::StreamError(e)),
            }

            unsafe {
                let ticks = self.interval_ms / (1000 / esp_idf_sys::configTICK_RATE_HZ as u32);
                esp_idf_sys::vTaskDelay(ticks);
            }
        }
    }
}
