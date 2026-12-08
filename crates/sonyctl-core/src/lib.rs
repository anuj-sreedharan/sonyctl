//! Core crate: headset domain types and I/O backends.
//!
//! No UI toolkit dependencies. Used by both `sonyctl-cli` and `sonyctl-app`.

#[cfg(target_os = "linux")]
pub mod audio;
#[cfg(target_os = "linux")]
pub mod bluez;
pub mod diagnose;
pub mod error;
pub mod model;
#[cfg(target_os = "linux")]
pub mod state;
#[cfg(target_os = "macos")]
#[path = "macos/state.rs"]
pub mod state;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::list_devices;
#[cfg(target_os = "linux")]
pub mod upower;

pub use error::{Error, Result};
pub use model::{
    AdapterContext, BackendError, BatteryDiagnosis, BatteryReading, BatterySource, HeadsetSnapshot,
    Profile, ProfileKind,
};
pub use state::Watcher;

/// Translate a Bluetooth MAC (`AA:BB:CC:DD:EE:FF`) into a BlueZ object path
/// fragment under a given adapter.
pub fn mac_to_path(adapter: &str, mac: &str) -> String {
    format!("{adapter}/dev_{}", mac.replace(':', "_"))
}

/// The PulseAudio/PipeWire card name BlueZ-via-pipewire publishes for a MAC.
pub fn mac_to_pulse_card(mac: &str) -> String {
    format!("bluez_card.{}", mac.replace(':', "_"))
}
