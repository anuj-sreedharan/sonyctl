//! RFCOMM client over IOBluetooth.
use std::ffi::{c_char, c_int, c_long, c_void, CString};
use std::{io, ptr::NonNull, time::Duration};

extern "C" {
    fn sonyctl_rfcomm_open(
        mac: *const c_char,
        channel: u8,
        timeout: f64,
        error: *mut c_int,
    ) -> *mut c_void;
    fn sonyctl_rfcomm_write(handle: *mut c_void, data: *const u8, length: usize) -> c_int;
    fn sonyctl_rfcomm_read(
        handle: *mut c_void,
        out: *mut u8,
        capacity: usize,
        timeout: f64,
    ) -> c_long;
    fn sonyctl_rfcomm_close(handle: *mut c_void);
}

/// A successful open takes ~200 ms. Just after another session closes, the
/// headset briefly refuses a new one, so retry before reporting failure.
const OPEN_TIMEOUT: Duration = Duration::from_secs(2);
const OPEN_ATTEMPTS: u32 = 3;
const IO_RETURN_NOT_ATTACHED: u32 = 0xe000_02d9;

/// Usable from the main thread, or from any other thread while the main thread
/// runs its run loop (as AppKit does).
#[derive(Debug)]
pub struct RfcommStream {
    handle: NonNull<c_void>,
    read_timeout: Duration,
}

impl RfcommStream {
    /// Connect to `mac`:`channel`. `read_timeout` applies to subsequent reads.
    pub fn connect(mac: &str, channel: u8, read_timeout: Duration) -> io::Result<Self> {
        let octets: Vec<&str> = mac.split(':').collect();
        if octets.len() != 6
            || octets
                .iter()
                .any(|o| o.len() != 2 || u8::from_str_radix(o, 16).is_err())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected 6 hex octets",
            ));
        }
        let mac = CString::new(mac)?;
        let mut error = 0;
        let mut handle = std::ptr::null_mut();
        for _ in 0..OPEN_ATTEMPTS {
            // SAFETY: `mac` and `error` outlive this synchronous call.
            handle = unsafe {
                sonyctl_rfcomm_open(
                    mac.as_ptr(),
                    channel,
                    OPEN_TIMEOUT.as_secs_f64(),
                    &mut error,
                )
            };
            if !handle.is_null() || error as u32 == IO_RETURN_NOT_ATTACHED {
                break;
            }
        }
        match NonNull::new(handle) {
            Some(handle) => Ok(Self {
                handle,
                read_timeout,
            }),
            None if error as u32 == IO_RETURN_NOT_ATTACHED => Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "headset is not connected to this Mac",
            )),
            None => Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                format!(
                    "headset refused the control channel (IOReturn 0x{:08x}); end any call and close Sound Connect on other devices, then retry",
                    error as u32
                ),
            )),
        }
    }

    pub fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        // SAFETY: the handle is live until drop; `buf` outlives the sync write.
        match unsafe { sonyctl_rfcomm_write(self.handle.as_ptr(), buf.as_ptr(), buf.len()) } {
            0 => Ok(()),
            code => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                format!("RFCOMM write failed (IOReturn 0x{:08x})", code as u32),
            )),
        }
    }

    /// Read up to `out.len()` bytes. Returns 0 on timeout.
    pub fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // SAFETY: the bridge writes at most `out.len()` bytes.
        let count = unsafe {
            sonyctl_rfcomm_read(
                self.handle.as_ptr(),
                out.as_mut_ptr(),
                out.len(),
                self.read_timeout.as_secs_f64(),
            )
        };
        usize::try_from(count).map_err(|_| {
            io::Error::new(
                io::ErrorKind::ConnectionReset,
                "headset closed the control channel",
            )
        })
    }
}

impl Drop for RfcommStream {
    fn drop(&mut self) {
        // SAFETY: releases the reference retained by open, exactly once.
        unsafe { sonyctl_rfcomm_close(self.handle.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_addresses_before_native_io() {
        for mac in [
            "",
            "bad",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:GG",
            "A:B:C:D:E:F",
        ] {
            let error = RfcommStream::connect(mac, 9, Duration::from_secs(1)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
