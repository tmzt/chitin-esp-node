use std::fmt;
use std::io::{Read, Write};

use network_transport::Frame;

#[derive(Debug)]
pub enum StreamError {
    IoError(std::io::Error),
    DecodeError(String),
    ChecksumMismatch,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StreamError::IoError(e) => write!(f, "stream I/O error: {}", e),
            StreamError::DecodeError(e) => write!(f, "frame decode error: {}", e),
            StreamError::ChecksumMismatch => write!(f, "frame checksum mismatch"),
        }
    }
}

impl std::error::Error for StreamError {}

impl From<std::io::Error> for StreamError {
    fn from(e: std::io::Error) -> Self {
        StreamError::IoError(e)
    }
}

/// Thin wrapper around a yamux stream that provides frame-level I/O.
pub struct YamuxStream {
    inner: yamux::Stream,
}

impl YamuxStream {
    pub fn new(stream: yamux::Stream) -> Self {
        YamuxStream { inner: stream }
    }

    /// Send a 16-byte frame over the yamux stream.
    pub fn send_frame(&mut self, frame: &Frame) -> Result<(), StreamError> {
        let encoded = frame.encode();
        self.inner.write_all(&encoded)?;
        self.inner.flush()?;
        Ok(())
    }

    /// Receive a 16-byte frame from the yamux stream.
    /// Blocks until exactly 16 bytes are available.
    pub fn recv_frame(&mut self) -> Result<Frame, StreamError> {
        let mut buf = [0u8; 16];
        self.inner.read_exact(&mut buf)?;
        Frame::decode(&buf).map_err(|e| StreamError::DecodeError(format!("{:?}", e)))
    }
}
