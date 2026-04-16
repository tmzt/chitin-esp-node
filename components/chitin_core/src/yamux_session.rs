use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::Poll;

use yamux::{Config, Connection, Mode, Stream};

use crate::tcp_transport::TcpConnection;
use crate::yamux_stream::YamuxStream;

#[derive(Debug)]
pub enum YamuxError {
    ConnectionError(String),
    StreamOpenFailed(String),
    PollerSpawnFailed,
}

impl fmt::Display for YamuxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            YamuxError::ConnectionError(e) => write!(f, "yamux connection: {e}"),
            YamuxError::StreamOpenFailed(e) => write!(f, "yamux stream: {e}"),
            YamuxError::PollerSpawnFailed => write!(f, "poller spawn failed"),
        }
    }
}

impl std::error::Error for YamuxError {}

const POLLER_STACK_SIZE: u32 = 8192;

/// Yamux session with background poller task.
/// TcpConnection implements AsyncRead/AsyncWrite directly (non-blocking lwIP).
pub struct YamuxSession {
    shutdown: Arc<AtomicBool>,
}

impl YamuxSession {
    pub fn new(tcp: TcpConnection) -> Result<(Self, YamuxStream), YamuxError> {
        let config = Config::default();
        let mut connection = Connection::new(tcp, config, Mode::Client);

        // Open outbound stream before spawning poller
        let stream: Stream = futures::executor::block_on(
            futures::future::poll_fn(|cx| connection.poll_new_outbound(cx))
        ).map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_clone = shutdown.clone();

        // Spawn poller on core 1
        let task_data = Box::new(PollerData { connection, shutdown: shutdown_clone });
        let data_ptr = Box::into_raw(task_data) as *mut std::ffi::c_void;
        let mut task_handle: esp_idf_sys::TaskHandle_t = std::ptr::null_mut();

        let ret = unsafe {
            esp_idf_sys::xTaskCreatePinnedToCore(
                Some(poller_entry),
                b"yamux_poll\0".as_ptr(),
                POLLER_STACK_SIZE,
                data_ptr,
                5,
                &mut task_handle,
                1,
            )
        };

        if ret != 1 {
            unsafe { let _ = Box::from_raw(data_ptr as *mut PollerData); }
            return Err(YamuxError::PollerSpawnFailed);
        }

        Ok((YamuxSession { shutdown }, YamuxStream::new(stream)))
    }
}

impl Drop for YamuxSession {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

struct PollerData {
    connection: Connection<TcpConnection>,
    shutdown: Arc<AtomicBool>,
}

unsafe impl Send for PollerData {}

extern "C" fn poller_entry(pv: *mut std::ffi::c_void) {
    let data = unsafe { Box::from_raw(pv as *mut PollerData) };
    poller_run(data.connection, data.shutdown);
    unsafe { esp_idf_sys::vTaskDelete(std::ptr::null_mut()); }
}

fn poller_run(mut conn: Connection<TcpConnection>, shutdown: Arc<AtomicBool>) {
    log::info!("[yamux] poller started");
    while !shutdown.load(Ordering::SeqCst) {
        let result = futures::executor::block_on(
            futures::future::poll_fn(|cx| {
                match conn.poll_next_inbound(cx) {
                    Poll::Ready(Some(Ok(_))) => Poll::Ready(Some(Ok(()))),
                    Poll::Ready(Some(Err(e))) => Poll::Ready(Some(Err(e))),
                    Poll::Ready(None) => Poll::Ready(None),
                    Poll::Pending => {
                        // Yield to FreeRTOS so other tasks run
                        // The waker was already triggered by poll_read returning Pending
                        Poll::Pending
                    }
                }
            })
        );
        match result {
            Some(Ok(())) => {}
            Some(Err(e)) => { log::error!("[yamux] {e}"); break; }
            None => { log::info!("[yamux] closed"); break; }
        }
    }
    log::info!("[yamux] poller exit");
}
