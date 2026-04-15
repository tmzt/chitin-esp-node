use std::fmt;

use network_transport::{Frame, MsgType};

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

/// Handles the ping/pong heartbeat protocol.
pub struct PingPongHandler {
    interval_ms: u32,
    timeout_ms: u32,
    sequence: u32,
    rtt_history: [u32; 10],
    rtt_count: usize,
}

impl PingPongHandler {
    pub fn new(interval_ms: u32, timeout_ms: u32) -> Self {
        PingPongHandler {
            interval_ms,
            timeout_ms,
            sequence: 0,
            rtt_history: [0; 10],
            rtt_count: 0,
        }
    }

    /// Get the current timestamp in milliseconds (truncated to u32).
    fn now_ms() -> u32 {
        unsafe {
            // esp_timer_get_time returns microseconds as i64
            (esp_idf_sys::esp_timer_get_time() / 1000) as u32
        }
    }

    /// Record an RTT value and return the rolling average.
    fn record_rtt(&mut self, rtt_ms: u32) -> u32 {
        let idx = self.rtt_count % 10;
        self.rtt_history[idx] = rtt_ms;
        self.rtt_count += 1;

        let count = self.rtt_count.min(10);
        let sum: u32 = self.rtt_history[..count].iter().sum();
        sum / count as u32
    }

    /// Reset the task watchdog timer to prevent system reset.
    fn feed_watchdog() {
        unsafe {
            esp_idf_sys::esp_task_wdt_reset();
        }
    }

    /// Run the ping/pong loop. Blocks until an error occurs.
    pub fn run(&mut self, stream: &mut YamuxStream, ui: &UiHandle) -> Result<(), PingError> {
        // Subscribe the current task to the task watchdog
        unsafe {
            esp_idf_sys::esp_task_wdt_add(std::ptr::null_mut());
        }

        let result = self.run_inner(stream, ui);

        // Unsubscribe from watchdog before returning
        unsafe {
            esp_idf_sys::esp_task_wdt_delete(std::ptr::null_mut());
        }

        result
    }

    fn run_inner(&mut self, stream: &mut YamuxStream, ui: &UiHandle) -> Result<(), PingError> {
        loop {
            // Feed the watchdog at the start of each ping cycle
            Self::feed_watchdog();

            self.sequence += 1;
            let seq = self.sequence;
            let send_ts = Self::now_ms();

            // Build and send a ping frame
            let ping = Frame::new(MsgType::Ping, 0, seq, send_ts.to_be_bytes());
            stream.send_frame(&ping)?;
            ui.log(&format!("Ping #{} sent (ts={})", seq, send_ts));

            // Wait for pong response
            match stream.recv_frame() {
                Ok(pong) => {
                    if pong.msg_type() != MsgType::Pong {
                        ui.log(&format!("Expected pong, got {:?}", pong.msg_type()));
                        continue;
                    }

                    if pong.sequence() != seq {
                        ui.log(&format!(
                            "Pong seq mismatch: expected {}, got {}",
                            seq,
                            pong.sequence()
                        ));
                        continue;
                    }

                    let recv_ts = Self::now_ms();
                    let rtt = recv_ts.wrapping_sub(send_ts);
                    let avg = self.record_rtt(rtt);

                    ui.update_rtt(rtt, avg, seq);
                    ui.log(&format!("Pong #{} recv RTT={}ms (avg={}ms)", seq, rtt, avg));
                }
                Err(StreamError::IoError(ref e))
                    if e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::WouldBlock =>
                {
                    ui.set_connection_status("Timeout");
                    ui.log(&format!("Timeout on #{}, reconnecting...", seq));
                    return Err(PingError::Timeout);
                }
                Err(e) => {
                    return Err(PingError::StreamError(e));
                }
            }

            // Wait for the next ping interval
            unsafe {
                let ticks =
                    self.interval_ms / (1000 / esp_idf_sys::configTICK_RATE_HZ as u32);
                esp_idf_sys::vTaskDelay(ticks);
            }
        }
    }
}
