use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use yamux::{Config, Connection, Mode};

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
            YamuxError::ConnectionError(e) => write!(f, "yamux connection error: {}", e),
            YamuxError::StreamOpenFailed(e) => write!(f, "yamux stream open failed: {}", e),
            YamuxError::PollerSpawnFailed => write!(f, "failed to spawn yamux poller task"),
        }
    }
}

impl std::error::Error for YamuxError {}

/// Stack size for the yamux poller FreeRTOS task (4 KB).
const POLLER_STACK_SIZE: u32 = 4096;

/// Wraps a yamux session over a `TcpConnection`.
/// The ESP32 node acts as a yamux client (dialer).
///
/// Internally spawns a dedicated FreeRTOS task to continuously poll the
/// yamux `Connection`, which is required for routing data to/from streams,
/// processing window updates, and handling yamux keepalives.
///
/// The calling task uses the `Control` handle to open streams and perform
/// sync I/O on the returned `yamux::Stream` handles.
pub struct YamuxSession {
    control: yamux::Control,
    shutdown: Arc<AtomicBool>,
    // We don't join the poller task — it exits on its own when shutdown is set
    // or the connection errors out. FreeRTOS tasks self-delete via vTaskDelete(NULL).
}

impl YamuxSession {
    /// Create a new yamux client session over the given TCP connection.
    ///
    /// This immediately spawns a poller task on core 1 that drives the yamux
    /// connection state machine. The poller runs until:
    /// - The shutdown flag is set (via `Drop`)
    /// - The connection errors out (TCP socket dies)
    /// - The connection is cleanly closed
    pub fn new(tcp: TcpConnection) -> Result<Self, YamuxError> {
        let mut config = Config::default();
        config.set_window_update_mode(yamux::WindowUpdateMode::OnRead);

        let connection = Connection::new(tcp, config, Mode::Client);
        let control = connection.control();
        let shutdown = Arc::new(AtomicBool::new(false));

        // Spawn the poller task
        let shutdown_clone = shutdown.clone();
        Self::spawn_poller_task(connection, shutdown_clone)?;

        Ok(YamuxSession { control, shutdown })
    }

    /// Open a new outbound yamux stream.
    ///
    /// This uses `block_on` to drive the async `Control::open_stream()` from
    /// the calling (sync) task. The actual connection polling happens in the
    /// dedicated poller task, so `open_stream` completes quickly once the
    /// yamux handshake frames are exchanged.
    pub fn open_stream(&mut self) -> Result<YamuxStream, YamuxError> {
        let stream = futures::executor::block_on(self.control.open_stream())
            .map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;
        Ok(YamuxStream::new(stream))
    }

    /// Spawn a FreeRTOS task that continuously polls `connection.next()` to
    /// drive the yamux state machine. Pinned to core 1.
    fn spawn_poller_task(
        connection: Connection<TcpConnection>,
        shutdown: Arc<AtomicBool>,
    ) -> Result<(), YamuxError> {
        // Box the closure data so we can pass a stable pointer to FreeRTOS
        let task_data = Box::new(PollerTaskData {
            connection,
            shutdown,
        });
        let data_ptr = Box::into_raw(task_data) as *mut std::ffi::c_void;

        let mut task_handle: esp_idf_sys::TaskHandle_t = std::ptr::null_mut();

        let ret = unsafe {
            esp_idf_sys::xTaskCreatePinnedToCore(
                Some(poller_task_entry),
                b"yamux_poll\0".as_ptr() as *const i8,
                POLLER_STACK_SIZE,
                data_ptr,
                5, // priority: slightly above default (1) but below critical
                &mut task_handle,
                1, // pin to core 1
            )
        };

        if ret != 1 {
            // pdPASS == 1 in FreeRTOS
            // Reclaim the data to avoid leak
            unsafe {
                let _ = Box::from_raw(data_ptr as *mut PollerTaskData);
            }
            return Err(YamuxError::PollerSpawnFailed);
        }

        Ok(())
    }
}

impl Drop for YamuxSession {
    fn drop(&mut self) {
        // Signal the poller task to exit
        self.shutdown.store(true, Ordering::SeqCst);

        // Best-effort graceful shutdown: send GoAway frame.
        // If the socket is dead, this blocks until SO_SNDTIMEO (10s).
        let _ = futures::executor::block_on(self.control.close());
    }
}

struct PollerTaskData {
    connection: Connection<TcpConnection>,
    shutdown: Arc<AtomicBool>,
}

/// FreeRTOS task entry point for the yamux connection poller.
///
/// This function is called by FreeRTOS with `pvParameters` pointing to a
/// heap-allocated `PollerTaskData`. It takes ownership, runs the poll loop,
/// then self-deletes via `vTaskDelete(NULL)`.
extern "C" fn poller_task_entry(pv_parameters: *mut std::ffi::c_void) {
    // Take ownership of the boxed data
    let data = unsafe { Box::from_raw(pv_parameters as *mut PollerTaskData) };
    poller_task_run(data.connection, data.shutdown);

    // Self-delete this FreeRTOS task
    unsafe {
        esp_idf_sys::vTaskDelete(std::ptr::null_mut());
    }
}

/// The actual poller loop. Drives `connection.next()` to process yamux frames.
fn poller_task_run(mut connection: Connection<TcpConnection>, shutdown: Arc<AtomicBool>) {
    use futures::StreamExt;

    log::info!("Yamux poller task started");

    while !shutdown.load(Ordering::SeqCst) {
        match futures::executor::block_on(connection.next()) {
            Some(Ok(_stream)) => {
                // Server-initiated stream — not expected in this protocol.
                // Log and drop.
                log::warn!("Unexpected inbound yamux stream, dropping");
            }
            Some(Err(e)) => {
                log::error!("Yamux connection error: {}", e);
                break;
            }
            None => {
                log::info!("Yamux connection closed cleanly");
                break;
            }
        }
    }

    log::info!("Yamux poller task exiting");
}
