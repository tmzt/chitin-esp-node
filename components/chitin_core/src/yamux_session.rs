use std::fmt;
use std::task::Poll;

use futures::io::AllowStdIo;
use yamux::{Config, Connection, Mode, Stream};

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

/// Wraps a yamux session over a `TcpConnection`.
/// Uses `AllowStdIo` to bridge sync lwIP sockets to yamux's async API.
pub struct YamuxSession {
    connection: Connection<AllowStdIo<TcpConnection>>,
}

impl YamuxSession {
    pub fn new(tcp: TcpConnection) -> Result<Self, YamuxError> {
        let config = Config::default();
        let io = AllowStdIo::new(tcp);
        let connection = Connection::new(io, config, Mode::Client);
        Ok(YamuxSession { connection })
    }

    /// Open a new outbound yamux stream.
    pub fn open_stream(&mut self) -> Result<YamuxStream, YamuxError> {
        let stream: Stream = futures::executor::block_on(
            futures::future::poll_fn(|cx| self.connection.poll_new_outbound(cx))
        ).map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;
        Ok(YamuxStream::new(stream))
    }

    /// Poll the connection to process incoming yamux frames.
    pub fn poll(&mut self) {
        let _ = futures::executor::block_on(futures::future::poll_fn(|cx| {
            match self.connection.poll_next_inbound(cx) {
                Poll::Ready(Some(Ok(_))) => {
                    log::warn!("Unexpected inbound yamux stream");
                    Poll::Ready(())
                }
                Poll::Ready(Some(Err(e))) => {
                    log::error!("Yamux error: {}", e);
                    Poll::Ready(())
                }
                Poll::Ready(None) => {
                    log::info!("Yamux closed");
                    Poll::Ready(())
                }
                Poll::Pending => Poll::Ready(()),
            }
        }));
    }
}
