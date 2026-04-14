use std::fmt;
use yamux::{Config, Connection, Mode};

use crate::tcp_transport::TcpConnection;
use crate::yamux_stream::YamuxStream;

#[derive(Debug)]
pub enum YamuxError {
    ConnectionError(String),
    StreamOpenFailed(String),
}

impl fmt::Display for YamuxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            YamuxError::ConnectionError(e) => write!(f, "yamux connection error: {}", e),
            YamuxError::StreamOpenFailed(e) => write!(f, "yamux stream open failed: {}", e),
        }
    }
}

impl std::error::Error for YamuxError {}

/// Wraps a yamux `Connection` over a `TcpConnection`.
/// The ESP32 node acts as a yamux client (dialer).
pub struct YamuxSession {
    connection: Connection<TcpConnection>,
}

impl YamuxSession {
    /// Create a new yamux client session over the given TCP connection.
    pub fn new(tcp: TcpConnection) -> Result<Self, YamuxError> {
        let mut config = Config::default();
        config.set_window_update_mode(yamux::WindowUpdateMode::OnRead);

        let connection = Connection::new(tcp, config, Mode::Client);

        Ok(YamuxSession { connection })
    }

    /// Open a new outbound yamux stream.
    pub fn open_stream(&mut self) -> Result<YamuxStream, YamuxError> {
        use futures::executor::block_on;

        // Drive the connection and open a stream using block_on
        // since the yamux crate is async-based.
        let stream = block_on(async {
            use futures::StreamExt;

            // Poll the connection to process any pending frames
            let ctrl = self.connection.control();
            let mut ctrl = ctrl;
            ctrl.open_stream().await
        })
        .map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;

        Ok(YamuxStream::new(stream))
    }
}

impl Drop for YamuxSession {
    fn drop(&mut self) {
        // Best-effort graceful shutdown: send GoAway frame
        use futures::executor::block_on;

        let mut ctrl = self.connection.control();
        let _ = block_on(async {
            ctrl.close().await
        });
        // Errors during shutdown are expected and ignored —
        // the socket may already be dead.
    }
}
