use std::fmt;

use futures::io::{AsyncReadExt, AsyncWriteExt};
use network_transport::{Frame, FRAME_HEADER_SIZE};

#[derive(Debug)]
pub enum StreamError {
    IoError(std::io::Error),
    DecodeError(String),
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StreamError::IoError(e) => write!(f, "I/O: {e}"),
            StreamError::DecodeError(e) => write!(f, "decode: {e}"),
        }
    }
}

impl std::error::Error for StreamError {}

impl From<std::io::Error> for StreamError {
    fn from(e: std::io::Error) -> Self { StreamError::IoError(e) }
}

/// Frame-level I/O over a yamux Stream.
pub struct YamuxStream {
    inner: yamux::Stream,
}

impl YamuxStream {
    pub fn new(stream: yamux::Stream) -> Self { YamuxStream { inner: stream } }

    pub fn send_frame(&mut self, frame: &Frame) -> Result<(), StreamError> {
        futures::executor::block_on(async {
            let encoded = frame.encode();
            self.inner.write_all(&encoded).await?;
            self.inner.flush().await?;
            Ok::<(), std::io::Error>(())
        })?;
        Ok(())
    }

    pub fn recv_frame(&mut self) -> Result<Frame, StreamError> {
        futures::executor::block_on(async {
            let mut header = [0u8; FRAME_HEADER_SIZE];
            self.inner.read_exact(&mut header).await.map_err(StreamError::IoError)?;

            let payload_len = u16::from_le_bytes([header[14], header[15]]) as usize * 4;
            let mut buf = Vec::with_capacity(FRAME_HEADER_SIZE + payload_len);
            buf.extend_from_slice(&header);
            if payload_len > 0 {
                buf.resize(FRAME_HEADER_SIZE + payload_len, 0);
                self.inner.read_exact(&mut buf[FRAME_HEADER_SIZE..]).await
                    .map_err(StreamError::IoError)?;
            }

            Frame::decode(&buf)
                .map(|(frame, _)| frame)
                .ok_or_else(|| StreamError::DecodeError("invalid frame".into()))
        })
    }
}
