//! Minimal RFCOMM client over the Linux Bluetooth socket family.
//!
//! Why not `bluer`? — we need open/connect/write/read/close on RFCOMM, and
//! that's three system calls. Pulling in `bluer` to avoid them costs
//! several MB of compile-time and a dependency on libdbus-glib.
//!
//! Async note: blocking RFCOMM I/O on a per-channel probe takes <1 s per
//! channel. We use blocking sockets with read timeouts and let
//! `tokio::task::spawn_blocking` carry the work.

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

const AF_BLUETOOTH: libc::c_int = 31;
const BTPROTO_RFCOMM: libc::c_int = 3;
const BDADDR_BREDR: u8 = 0x00;

/// `sockaddr_rc` from `bluetooth/rfcomm.h`.
///
/// The kernel struct is naturally aligned: `sa_family_t` (u16) forces a
/// minimum 2-byte alignment, so the trailing `u8 rc_channel` is padded to
/// 10 bytes total. Using `repr(C, packed)` (9 bytes) trips EINVAL on
/// `connect()` because the kernel reads `sizeof = 10`.
#[repr(C)]
#[allow(non_snake_case)]
struct SockaddrRc {
    rc_family: libc::sa_family_t,
    rc_bdaddr: [u8; 6], // little-endian byte order in the kernel
    rc_channel: u8,
    _pad: u8,
}

#[derive(Debug)]
pub struct RfcommStream {
    fd: OwnedFd,
}

impl RfcommStream {
    /// Connect to `mac`:`channel`. `read_timeout` applies to subsequent reads.
    pub fn connect(mac: &str, channel: u8, read_timeout: Duration) -> io::Result<Self> {
        let bdaddr = parse_bdaddr(mac)?;

        // SAFETY: we own the returned fd via OwnedFd.
        let raw = unsafe { libc::socket(AF_BLUETOOTH, libc::SOCK_STREAM, BTPROTO_RFCOMM) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let owned = unsafe { OwnedFd::from_raw_fd(raw) };

        let addr = SockaddrRc {
            rc_family: AF_BLUETOOTH as u16,
            rc_bdaddr: bdaddr,
            rc_channel: channel,
            _pad: 0,
        };
        let _ = BDADDR_BREDR;

        let rc = unsafe {
            libc::connect(
                owned.as_raw_fd(),
                &addr as *const _ as *const libc::sockaddr,
                std::mem::size_of::<SockaddrRc>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }

        // Set read timeout via SO_RCVTIMEO.
        let tv = libc::timeval {
            tv_sec: read_timeout.as_secs() as libc::time_t,
            tv_usec: read_timeout.subsec_micros() as libc::suseconds_t,
        };
        let rc = unsafe {
            libc::setsockopt(
                owned.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                &tv as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(Self { fd: owned })
    }

    pub fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        let mut s = unsafe { ManuallyOwned::new(self.fd.as_raw_fd()) };
        Write::write_all(&mut s, buf)
    }

    /// Read up to `out.len()` bytes. Returns 0 on timeout (per SO_RCVTIMEO),
    /// which we treat as "no response" rather than an error so the caller
    /// can keep probing.
    pub fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut s = unsafe { ManuallyOwned::new(self.fd.as_raw_fd()) };
        match Read::read(&mut s, out) {
            Ok(n) => Ok(n),
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }
}

/// Parse `AA:BB:CC:DD:EE:FF` into the 6-byte little-endian array the kernel
/// wants in `rc_bdaddr`.
fn parse_bdaddr(mac: &str) -> io::Result<[u8; 6]> {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected 6 hex octets",
        ));
    }
    let mut be = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        be[i] = u8::from_str_radix(p, 16)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
    }
    // Kernel wants little-endian: reverse.
    be.reverse();
    Ok(be)
}

/// Adapter that lets `Read`/`Write` work against a raw fd we own elsewhere
/// (so the kernel doesn't get a duplicate close).
struct ManuallyOwned {
    fd: libc::c_int,
}
impl ManuallyOwned {
    /// SAFETY: caller must guarantee the fd outlives this struct.
    unsafe fn new(fd: libc::c_int) -> Self {
        Self { fd }
    }
}
impl Read for ManuallyOwned {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let rc = unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(rc as usize)
        }
    }
}
impl Write for ManuallyOwned {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let rc = unsafe { libc::write(self.fd, buf.as_ptr() as *const libc::c_void, buf.len()) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(rc as usize)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bdaddr_endianness() {
        // AA:BB:CC:DD:EE:FF → kernel order FF:EE:DD:CC:BB:AA
        let b = parse_bdaddr("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(b, [0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa]);
    }
}
