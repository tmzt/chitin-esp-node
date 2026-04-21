use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::io::{AsyncRead, AsyncWrite};

#[derive(Debug)]
pub enum TcpError {
    SocketCreate(i32),
    Connect(i32),
    Send(i32),
    Recv(i32),
    Timeout,
    InvalidAddress,
}

impl fmt::Display for TcpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TcpError::SocketCreate(e) => write!(f, "socket: errno {e}"),
            TcpError::Connect(e) => write!(f, "connect: errno {e}"),
            TcpError::Send(e) => write!(f, "send: errno {e}"),
            TcpError::Recv(e) => write!(f, "recv: errno {e}"),
            TcpError::Timeout => write!(f, "timeout"),
            TcpError::InvalidAddress => write!(f, "bad address"),
        }
    }
}

impl std::error::Error for TcpError {}

impl From<TcpError> for io::Error {
    fn from(e: TcpError) -> io::Error {
        match e {
            TcpError::Timeout => io::Error::new(io::ErrorKind::TimedOut, e),
            _ => io::Error::new(io::ErrorKind::Other, e),
        }
    }
}

/// Non-blocking TCP connection over lwIP.
/// Implements `AsyncRead` + `AsyncWrite` for yamux.
///
/// `idle_start_ms` is set on the first EAGAIN of a read-stall and reset on
/// each successful byte. If it exceeds `POLL_IDLE_TIMEOUT_MS` we return
/// `ErrorKind::WouldBlock` so the outer loop (which drives the push-to-talk
/// poll) can iterate instead of spinning forever in `block_on(read_exact)`.
pub struct TcpConnection {
    fd: i32,
    idle_start_ms: std::cell::Cell<u32>,
}

/// Max wall-clock the reader sleeps inside a single recv before yielding
/// WouldBlock. Balances: long enough that a full yamux frame usually
/// arrives atomically (avoids mid-frame truncation), short enough that the
/// Rust poll loop picks up button presses quickly.
const POLL_IDLE_TIMEOUT_MS: u32 = 100;

// lwIP socket fd is thread-safe; Cell<u32> is !Sync but we never share refs
// across tasks (the connection is owned by the single node loop).
unsafe impl Send for TcpConnection {}
unsafe impl Sync for TcpConnection {}
impl Unpin for TcpConnection {}

impl TcpConnection {
    /// Connect (blocking) then switch to non-blocking mode.
    pub fn connect(host: &str, port: u16) -> Result<Self, TcpError> {
        let addr: Ipv4Addr = if let Ok(ip) = host.parse() {
            ip
        } else {
            Self::resolve(host)?
        };

        unsafe {
            let fd = esp_idf_sys::lwip_socket(
                esp_idf_sys::AF_INET as i32,
                esp_idf_sys::SOCK_STREAM as i32,
                0,
            );
            if fd < 0 { return Err(TcpError::SocketCreate(Self::errno())); }

            let sin = esp_idf_sys::sockaddr_in {
                sin_len: std::mem::size_of::<esp_idf_sys::sockaddr_in>() as u8,
                sin_family: esp_idf_sys::AF_INET as u8,
                sin_port: port.to_be(),
                sin_addr: esp_idf_sys::in_addr { s_addr: u32::from(addr).to_be() },
                sin_zero: [0; 8],
            };

            // Blocking connect
            let ret = esp_idf_sys::lwip_connect(
                fd,
                &sin as *const _ as *const esp_idf_sys::sockaddr,
                std::mem::size_of::<esp_idf_sys::sockaddr_in>() as u32,
            );
            if ret != 0 {
                let e = Self::errno();
                esp_idf_sys::lwip_close(fd);
                return Err(TcpError::Connect(e));
            }

            let conn = TcpConnection { fd, idle_start_ms: std::cell::Cell::new(0) };
            conn.set_keepalive();
            conn.set_nodelay();
            conn.set_nonblocking();
            Ok(conn)
        }
    }

    fn resolve(host: &str) -> Result<Ipv4Addr, TcpError> {
        let c_host = std::ffi::CString::new(host).map_err(|_| TcpError::InvalidAddress)?;
        unsafe {
            let mut result: *mut esp_idf_sys::addrinfo = std::ptr::null_mut();
            let hints = esp_idf_sys::addrinfo {
                ai_flags: 0,
                ai_family: esp_idf_sys::AF_INET as i32,
                ai_socktype: esp_idf_sys::SOCK_STREAM as i32,
                ai_protocol: 0,
                ai_addrlen: 0,
                ai_addr: std::ptr::null_mut(),
                ai_canonname: std::ptr::null_mut(),
                ai_next: std::ptr::null_mut(),
            };
            let ret = esp_idf_sys::lwip_getaddrinfo(
                c_host.as_ptr(), std::ptr::null(), &hints, &mut result,
            );
            if ret != 0 || result.is_null() {
                if !result.is_null() { esp_idf_sys::lwip_freeaddrinfo(result); }
                return Err(TcpError::InvalidAddress);
            }
            let sa = &*((*result).ai_addr as *const esp_idf_sys::sockaddr_in);
            let ip_be = sa.sin_addr.s_addr;
            esp_idf_sys::lwip_freeaddrinfo(result);
            let b = ip_be.to_ne_bytes();
            Ok(Ipv4Addr::new(b[0], b[1], b[2], b[3]))
        }
    }

    fn set_keepalive(&self) {
        unsafe {
            let v: i32 = 1;
            esp_idf_sys::lwip_setsockopt(self.fd,
                esp_idf_sys::SOL_SOCKET as i32, esp_idf_sys::SO_KEEPALIVE as i32,
                &v as *const _ as *const _, 4);
        }
    }

    fn set_nodelay(&self) {
        unsafe {
            let v: i32 = 1;
            esp_idf_sys::lwip_setsockopt(self.fd,
                esp_idf_sys::IPPROTO_TCP as i32, esp_idf_sys::TCP_NODELAY as i32,
                &v as *const _ as *const _, 4);
        }
    }

    fn set_nonblocking(&self) {
        unsafe {
            let flags = esp_idf_sys::lwip_fcntl(self.fd, esp_idf_sys::F_GETFL as i32, 0);
            esp_idf_sys::lwip_fcntl(self.fd, esp_idf_sys::F_SETFL as i32,
                flags | esp_idf_sys::O_NONBLOCK as i32);
        }
    }

    unsafe fn errno() -> i32 { *esp_idf_sys::__errno() }

    fn is_wouldblock(errno: i32) -> bool {
        errno == esp_idf_sys::EAGAIN as i32 || errno == esp_idf_sys::EWOULDBLOCK as i32
    }
}

impl AsyncRead for TcpConnection {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8])
        -> Poll<io::Result<usize>>
    {
        unsafe {
            let ret = esp_idf_sys::lwip_recv(
                self.fd, buf.as_mut_ptr() as *mut _, buf.len(), 0,
            );
            if ret > 0 {
                self.idle_start_ms.set(0); // data arrived — clear the idle window
                Poll::Ready(Ok(ret as usize))
            } else if ret == 0 {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::ConnectionReset, "closed")))
            } else {
                let e = Self::errno();
                if Self::is_wouldblock(e) {
                    let now_ms = (esp_idf_sys::esp_timer_get_time() / 1000) as u32;
                    let start = self.idle_start_ms.get();
                    if start == 0 {
                        self.idle_start_ms.set(now_ms);
                    } else if now_ms.wrapping_sub(start) >= POLL_IDLE_TIMEOUT_MS {
                        // Yield control back so the outer node loop can
                        // poll the push-to-talk button / mute state / ping
                        // scheduler. On the next recv attempt this field
                        // resets to 0 above and the window starts fresh.
                        self.idle_start_ms.set(0);
                        return Poll::Ready(Err(io::Error::from(io::ErrorKind::WouldBlock)));
                    }
                    esp_idf_sys::vTaskDelay(1);
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(Err(TcpError::Recv(e).into()))
                }
            }
        }
    }
}

impl AsyncWrite for TcpConnection {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8])
        -> Poll<io::Result<usize>>
    {
        unsafe {
            let ret = esp_idf_sys::lwip_send(
                self.fd, buf.as_ptr() as *const _, buf.len(), 0,
            );
            if ret >= 0 {
                Poll::Ready(Ok(ret as usize))
            } else {
                let e = Self::errno();
                if Self::is_wouldblock(e) {
                    unsafe { esp_idf_sys::vTaskDelay(1); }
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(Err(TcpError::Send(e).into()))
                }
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(())) // TCP_NODELAY
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        unsafe { esp_idf_sys::lwip_shutdown(self.fd, 2); }
        Poll::Ready(Ok(()))
    }
}

impl Drop for TcpConnection {
    fn drop(&mut self) {
        unsafe { esp_idf_sys::lwip_close(self.fd); }
    }
}
