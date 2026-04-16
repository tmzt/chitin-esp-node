use std::fmt;
use std::io::{self, Read, Write};
use std::net::Ipv4Addr;

/// Errors from TCP operations.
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
            TcpError::SocketCreate(e) => write!(f, "socket create failed: errno {}", e),
            TcpError::Connect(e) => write!(f, "connect failed: errno {}", e),
            TcpError::Send(e) => write!(f, "send failed: errno {}", e),
            TcpError::Recv(e) => write!(f, "recv failed: errno {}", e),
            TcpError::Timeout => write!(f, "operation timed out"),
            TcpError::InvalidAddress => write!(f, "invalid IP address"),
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

/// A TCP connection wrapping a lwIP BSD socket.
pub struct TcpConnection {
    fd: i32,
}

impl TcpConnection {
    /// Connect to the given host:port via a TCP socket.
    /// Accepts both IP addresses and hostnames (resolved via lwIP DNS).
    pub fn connect(host: &str, port: u16) -> Result<Self, TcpError> {
        let addr: Ipv4Addr = if let Ok(ip) = host.parse() {
            ip
        } else {
            // DNS resolve via lwIP
            Self::resolve(host)?
        };

        unsafe {
            // Create socket
            let fd = esp_idf_sys::lwip_socket(
                esp_idf_sys::AF_INET as i32,
                esp_idf_sys::SOCK_STREAM as i32,
                0,
            );
            if fd < 0 {
                return Err(TcpError::SocketCreate(Self::errno()));
            }

            // Build sockaddr_in
            let sin = esp_idf_sys::sockaddr_in {
                sin_len: std::mem::size_of::<esp_idf_sys::sockaddr_in>() as u8,
                sin_family: esp_idf_sys::AF_INET as u8,
                sin_port: port.to_be(),
                sin_addr: esp_idf_sys::in_addr {
                    s_addr: u32::from(addr).to_be(),
                },
                sin_zero: [0; 8],
            };

            // Connect
            let ret = esp_idf_sys::lwip_connect(
                fd,
                &sin as *const esp_idf_sys::sockaddr_in as *const esp_idf_sys::sockaddr,
                std::mem::size_of::<esp_idf_sys::sockaddr_in>() as u32,
            );
            if ret != 0 {
                let err = Self::errno();
                esp_idf_sys::lwip_close(fd);
                return Err(TcpError::Connect(err));
            }

            let conn = TcpConnection { fd };
            conn.set_keepalive();
            conn.set_nodelay();
            conn.set_recv_timeout(10_000);
            conn.set_send_timeout(10_000);

            Ok(conn)
        }
    }

    /// Resolve a hostname to IPv4 via lwIP DNS.
    fn resolve(host: &str) -> Result<Ipv4Addr, TcpError> {
        let c_host = std::ffi::CString::new(host).map_err(|_| TcpError::InvalidAddress)?;
        unsafe {
            let he = esp_idf_sys::lwip_getaddrinfo as *const (); // check it exists
            let _ = he;
            // Use getaddrinfo for DNS resolution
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
                c_host.as_ptr(),
                std::ptr::null(),
                &hints,
                &mut result,
            );
            if ret != 0 || result.is_null() {
                if !result.is_null() {
                    esp_idf_sys::lwip_freeaddrinfo(result);
                }
                return Err(TcpError::InvalidAddress);
            }
            let sa = &*((*result).ai_addr as *const esp_idf_sys::sockaddr_in);
            let ip_be = sa.sin_addr.s_addr;
            esp_idf_sys::lwip_freeaddrinfo(result);
            let bytes = ip_be.to_ne_bytes();
            Ok(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]))
        }
    }

    fn set_keepalive(&self) {
        unsafe {
            let enable: i32 = 1;
            esp_idf_sys::lwip_setsockopt(
                self.fd,
                esp_idf_sys::SOL_SOCKET as i32,
                esp_idf_sys::SO_KEEPALIVE as i32,
                &enable as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    fn set_nodelay(&self) {
        unsafe {
            let enable: i32 = 1;
            esp_idf_sys::lwip_setsockopt(
                self.fd,
                esp_idf_sys::IPPROTO_TCP as i32,
                esp_idf_sys::TCP_NODELAY as i32,
                &enable as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }

    pub fn set_recv_timeout(&self, timeout_ms: u32) {
        unsafe {
            let tv = esp_idf_sys::timeval {
                tv_sec: (timeout_ms / 1000) as _,
                tv_usec: ((timeout_ms % 1000) * 1000) as _,
            };
            esp_idf_sys::lwip_setsockopt(
                self.fd,
                esp_idf_sys::SOL_SOCKET as i32,
                esp_idf_sys::SO_RCVTIMEO as i32,
                &tv as *const esp_idf_sys::timeval as *const _,
                std::mem::size_of::<esp_idf_sys::timeval>() as u32,
            );
        }
    }

    pub fn set_send_timeout(&self, timeout_ms: u32) {
        unsafe {
            let tv = esp_idf_sys::timeval {
                tv_sec: (timeout_ms / 1000) as _,
                tv_usec: ((timeout_ms % 1000) * 1000) as _,
            };
            esp_idf_sys::lwip_setsockopt(
                self.fd,
                esp_idf_sys::SOL_SOCKET as i32,
                esp_idf_sys::SO_SNDTIMEO as i32,
                &tv as *const esp_idf_sys::timeval as *const _,
                std::mem::size_of::<esp_idf_sys::timeval>() as u32,
            );
        }
    }

    unsafe fn errno() -> i32 {
        *esp_idf_sys::__errno()
    }
}

impl Read for TcpConnection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        unsafe {
            let ret = esp_idf_sys::lwip_recv(
                self.fd,
                buf.as_mut_ptr() as *mut _,
                buf.len(),
                0,
            );
            if ret < 0 {
                Err(TcpError::Recv(Self::errno()).into())
            } else if ret == 0 {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "connection closed"))
            } else {
                Ok(ret as usize)
            }
        }
    }
}

impl Write for TcpConnection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        unsafe {
            let ret = esp_idf_sys::lwip_send(
                self.fd,
                buf.as_ptr() as *const _,
                buf.len(),
                0,
            );
            if ret < 0 {
                Err(TcpError::Send(Self::errno()).into())
            } else {
                Ok(ret as usize)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(()) // TCP_NODELAY is set, no buffering
    }
}

impl Drop for TcpConnection {
    fn drop(&mut self) {
        unsafe {
            esp_idf_sys::lwip_close(self.fd);
        }
    }
}
