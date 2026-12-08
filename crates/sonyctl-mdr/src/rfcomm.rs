//! Platform boundary for the research RFCOMM transport.
#[cfg(target_os = "linux")]
#[path = "rfcomm_linux.rs"]
mod platform;
#[cfg(target_os = "linux")]
pub use platform::RfcommStream;

#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
pub struct RfcommStream {
    _private: (),
}

#[cfg(not(target_os = "linux"))]
impl RfcommStream {
    pub fn connect(_: &str, _: u8, _: std::time::Duration) -> std::io::Result<Self> {
        Err(unsupported())
    }
    pub fn write_all(&mut self, _: &[u8]) -> std::io::Result<()> {
        Err(unsupported())
    }
    pub fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(unsupported())
    }
}

#[cfg(not(target_os = "linux"))]
fn unsupported() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Sony MDR RFCOMM research controls currently require Linux; macOS supports monitoring and connection controls",
    )
}

#[cfg(all(test, not(target_os = "linux")))]
mod tests {
    #[test]
    fn unsupported_transport_fails_without_opening_a_socket() {
        let error =
            super::RfcommStream::connect("AA:BB:CC:DD:EE:FF", 9, std::time::Duration::from_secs(1))
                .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    }
}
