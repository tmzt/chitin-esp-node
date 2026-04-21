use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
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

/// Connection lifecycle state, shared via AtomicU32 between poller and main loop.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnState {
    Active = 0,
    Dead = 1,
    Shutdown = 2,
}

impl ConnState {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Active,
            1 => Self::Dead,
            _ => Self::Shutdown,
        }
    }
}

/// Shared connection state — polled by main loop, set by poller or drop.
pub type SharedConnState = Arc<AtomicU32>;

/// Yamux session with background poller task.
pub struct YamuxSession {
    state: SharedConnState,
}

impl YamuxSession {
    pub fn new(tcp: TcpConnection) -> Result<(Self, YamuxStream, SharedConnState), YamuxError> {
        let config = Config::default();
        let mut connection = Connection::new(tcp, config, Mode::Client);

        // Open outbound stream before spawning poller
        let stream: Stream = futures::executor::block_on(
            futures::future::poll_fn(|cx| connection.poll_new_outbound(cx))
        ).map_err(|e| YamuxError::StreamOpenFailed(e.to_string()))?;

        let state = Arc::new(AtomicU32::new(ConnState::Active as u32));
        let state_clone = state.clone();

        // Spawn poller on core 1
        let task_data = Box::new(PollerData { connection, state: state_clone });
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

        let state_ret = state.clone();
        Ok((YamuxSession { state }, YamuxStream::new(stream), state_ret))
    }
}

impl Drop for YamuxSession {
    fn drop(&mut self) {
        self.state.store(ConnState::Shutdown as u32, Ordering::SeqCst);
    }
}

struct PollerData {
    connection: Connection<TcpConnection>,
    state: SharedConnState,
}

unsafe impl Send for PollerData {}

extern "C" fn poller_entry(pv: *mut std::ffi::c_void) {
    let data = unsafe { Box::from_raw(pv as *mut PollerData) };
    poller_run(data.connection, data.state);
    unsafe { esp_idf_sys::vTaskDelete(std::ptr::null_mut()); }
}

fn poller_run(mut conn: Connection<TcpConnection>, state: SharedConnState) {
    log::info!("[yamux] poller started");

    use std::task::{RawWaker, RawWakerVTable, Waker};
    fn noop(_: *const ()) {}
    fn noop_clone(p: *const ()) -> RawWaker { RawWaker::new(p, &VTABLE) }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(noop_clone, noop, noop, noop);
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = std::task::Context::from_waker(&waker);

    loop {
        let s = ConnState::from_u32(state.load(Ordering::SeqCst));
        if s != ConnState::Active {
            break;
        }

        match conn.poll_next_inbound(&mut cx) {
            Poll::Ready(Some(Ok(_))) => {
                log::warn!("[yamux] unexpected inbound stream");
            }
            Poll::Ready(Some(Err(e))) => {
                log::error!("[yamux] connection error: {e}");
                state.store(ConnState::Dead as u32, Ordering::SeqCst);
                break;
            }
            Poll::Ready(None) => {
                log::info!("[yamux] connection closed");
                state.store(ConnState::Dead as u32, Ordering::SeqCst);
                break;
            }
            Poll::Pending => {
                unsafe { esp_idf_sys::vTaskDelay(1); }
            }
        }
    }
    log::info!("[yamux] poller exit");
}
