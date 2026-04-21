use std::fmt;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWriteExt};
use futures::task::{waker_ref, ArcWake};
use network_transport::{Frame, FRAME_HEADER_SIZE};

#[derive(Debug)]
pub enum StreamError {
    IoError(io::Error),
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

impl From<io::Error> for StreamError {
    fn from(e: io::Error) -> Self { StreamError::IoError(e) }
}

/// Upper bound per `recv_frame` call. After this the call returns
/// `ErrorKind::WouldBlock` so the node loop can poll the TALK button,
/// run the ping scheduler, etc. Partial frame bytes are preserved in
/// `recv_buf` across calls — the next `recv_frame` resumes where this
/// one left off.
const RECV_BUDGET_MS: u32 = 80;

/// Chunk size for each non-blocking read attempt.
const READ_CHUNK: usize = 1024;

/// Frame-level I/O over a yamux Stream with cooperative yielding.
/// `recv_frame` is non-blocking in the sense that it never parks the
/// caller for longer than RECV_BUDGET_MS even when no data arrives.
pub struct YamuxStream {
    inner: yamux::Stream,
    recv_buf: Vec<u8>,
}

struct Noop;
impl ArcWake for Noop { fn wake_by_ref(_: &std::sync::Arc<Self>) {} }

impl YamuxStream {
    pub fn new(stream: yamux::Stream) -> Self {
        YamuxStream { inner: stream, recv_buf: Vec::with_capacity(2 * FRAME_HEADER_SIZE) }
    }

    pub fn send_frame(&mut self, frame: &Frame) -> Result<(), StreamError> {
        futures::executor::block_on(async {
            let encoded = frame.encode();
            self.inner.write_all(&encoded).await?;
            self.inner.flush().await?;
            Ok::<(), io::Error>(())
        })?;
        Ok(())
    }

    /// Read a full `Frame` from the stream, or return `WouldBlock` if no
    /// complete frame arrives within RECV_BUDGET_MS. Partially received
    /// bytes are retained in `recv_buf` between calls.
    pub fn recv_frame(&mut self) -> Result<Frame, StreamError> {
        let start = now_ms();

        loop {
            // Do we already have a complete frame in the buffer?
            if let Some(frame) = self.try_decode()? {
                return Ok(frame);
            }

            // No full frame yet — try to pull more bytes from the stream.
            match self.poll_once()? {
                Some(n) if n > 0 => continue, // made progress, retry decode
                _ => {}
            }

            // Nothing pending right now. Bail if budget used up, else yield.
            if now_ms().wrapping_sub(start) >= RECV_BUDGET_MS {
                return Err(StreamError::IoError(io::Error::from(io::ErrorKind::WouldBlock)));
            }
            unsafe { esp_idf_sys::vTaskDelay(1); }
        }
    }

    /// Attempt a single non-blocking poll of the underlying stream,
    /// appending any bytes read to `recv_buf`. Returns:
    ///   Ok(Some(n)) — n > 0 bytes read
    ///   Ok(None)    — Pending (no data available right now)
    ///   Err(...)    — I/O error (or EOF)
    fn poll_once(&mut self) -> io::Result<Option<usize>> {
        let mut chunk = [0u8; READ_CHUNK];
        let arc_noop = std::sync::Arc::new(Noop);
        let waker = waker_ref(&arc_noop);
        let mut cx = Context::from_waker(&waker);
        match Pin::new(&mut self.inner).poll_read(&mut cx, &mut chunk) {
            Poll::Ready(Ok(0)) => {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "yamux stream EOF"))
            }
            Poll::Ready(Ok(n)) => {
                self.recv_buf.extend_from_slice(&chunk[..n]);
                Ok(Some(n))
            }
            Poll::Ready(Err(e)) => Err(e),
            Poll::Pending => Ok(None),
        }
    }

    /// If `recv_buf` holds a complete frame, drain it and decode.
    fn try_decode(&mut self) -> Result<Option<Frame>, StreamError> {
        if self.recv_buf.len() < FRAME_HEADER_SIZE {
            return Ok(None);
        }
        let len_words = u16::from_le_bytes([self.recv_buf[14], self.recv_buf[15]]) as usize;
        let total = FRAME_HEADER_SIZE + len_words * 4;
        if self.recv_buf.len() < total {
            return Ok(None);
        }

        // Drain the frame bytes, leaving any extra for next call.
        let frame_bytes: Vec<u8> = self.recv_buf.drain(..total).collect();
        match Frame::decode(&frame_bytes) {
            Some((frame, _)) => Ok(Some(frame)),
            None => Err(StreamError::DecodeError("invalid frame".into())),
        }
    }
}

fn now_ms() -> u32 {
    unsafe { (esp_idf_sys::esp_timer_get_time() / 1000) as u32 }
}
