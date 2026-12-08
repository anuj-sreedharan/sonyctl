use thiserror::Error;

/// Errors surfaced from the public API.
///
/// Backend-level transient errors (e.g. UPower temporarily unavailable) are
/// NOT in this enum — they are stashed on `HeadsetSnapshot::errors` so a
/// single failing backend never breaks the whole snapshot.
#[derive(Debug, Error)]
pub enum Error {
    #[cfg(target_os = "linux")]
    #[error("D-Bus error: {0}")]
    Dbus(#[from] zbus::Error),

    #[cfg(target_os = "linux")]
    #[error("D-Bus FDO error: {0}")]
    Fdo(#[from] zbus::fdo::Error),

    #[cfg(target_os = "linux")]
    #[error("zvariant error: {0}")]
    Zvariant(#[from] zvariant::Error),

    #[error("invalid MAC address: {0}")]
    InvalidMac(String),

    #[error("device not found at {0}")]
    DeviceNotFound(String),

    #[error("operation not supported: {0}")]
    Unsupported(&'static str),

    #[error("subprocess `{cmd}` failed: {message}")]
    Subprocess { cmd: String, message: String },

    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Validate a colon-separated 6-byte MAC.
pub fn validate_mac(mac: &str) -> Result<()> {
    let bytes: Vec<&str> = mac.split(':').collect();
    if bytes.len() != 6 || bytes.iter().any(|b| b.len() != 2 || u8::from_str_radix(b, 16).is_err())
    {
        return Err(Error::InvalidMac(mac.to_string()));
    }
    Ok(())
}
