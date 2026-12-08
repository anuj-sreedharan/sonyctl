use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// One full read of all available facts about the headset at one moment.
///
/// Backends fill in fields they own and never overwrite fields they don't.
/// `errors` carries per-backend transient failures.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeadsetSnapshot {
    pub timestamp: DateTime<Utc>,
    pub object_path: String,

    pub address: Option<String>,
    pub name: Option<String>,
    pub alias: Option<String>,
    pub icon: Option<String>,
    pub modalias: Option<String>,

    pub connected: Option<bool>,
    pub paired: Option<bool>,
    pub trusted: Option<bool>,
    pub wake_allowed: Option<bool>,

    pub uuids: Vec<String>,

    pub pipewire_profile: Option<String>,
    pub pipewire_codec: Option<String>,
    /// All profiles offered by the bluez_card for this MAC.
    pub available_profiles: Vec<Profile>,

    pub battery: Option<BatteryReading>,
    pub battery_diagnosis: BatteryDiagnosis,

    pub adapter: AdapterContext,
    pub errors: Vec<BackendError>,
}

impl HeadsetSnapshot {
    pub fn new(object_path: impl Into<String>) -> Self {
        Self {
            timestamp: Utc::now(),
            object_path: object_path.into(),
            address: None,
            name: None,
            alias: None,
            icon: None,
            modalias: None,
            connected: None,
            paired: None,
            trusted: None,
            wake_allowed: None,
            uuids: Vec::new(),
            pipewire_profile: None,
            pipewire_codec: None,
            available_profiles: Vec::new(),
            battery: None,
            battery_diagnosis: BatteryDiagnosis::Unknown,
            adapter: AdapterContext::default(),
            errors: Vec::new(),
        }
    }

    /// Convenience: human-friendly device label.
    pub fn label(&self) -> &str {
        self.alias
            .as_deref()
            .or(self.name.as_deref())
            .unwrap_or("Headset")
    }
}

/// A pactl/PipeWire profile entry on the headset's bluez_card.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub description: String,
    pub available: bool,
    pub kind: ProfileKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProfileKind {
    Off,
    A2dpSink,
    HeadsetHeadUnit,
    Other,
}

impl Profile {
    pub fn classify(name: &str) -> ProfileKind {
        let n = name.to_ascii_lowercase();
        if n == "off" {
            ProfileKind::Off
        } else if n.starts_with("a2dp") {
            ProfileKind::A2dpSink
        } else if n.contains("headset") || n.contains("handsfree") || n.contains("hfp") {
            ProfileKind::HeadsetHeadUnit
        } else {
            ProfileKind::Other
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdapterContext {
    /// True if BlueZ exposes `org.bluez.BatteryProviderManager1` on the adapter.
    pub battery_provider_manager_present: bool,
    pub experimental_features: Vec<String>,
    pub adapter_path: Option<String>,
    pub adapter_address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendError {
    pub backend: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryReading {
    pub percent: u8,
    pub source: BatterySource,
    pub approximate: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum BatterySource {
    BlueZBattery1,
    UPower,
    BlueZGATT,
    HfpRfcomm,
    SonyVendorProtocol,
    MacOSSystemProfiler,
    MacOSPowerManagement,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum BatteryDiagnosis {
    /// A battery percentage was successfully obtained.
    Available,
    /// The headset is not currently `Connected=true`.
    DeviceDisconnected,
    /// `Battery1` is missing on the device path.
    BlueZBattery1Missing,
    /// UPower has no entry for this device (informational, not actionable).
    UPowerNoMatchingDevice,
    /// Adapter has no `BatteryProviderManager1` — bluetoothd is not in
    /// `--experimental` mode. Most actionable cause.
    BatteryProviderAvailableButNoProviderObject,
    /// Headset is in A2DP-only profile and battery flows through HFP only.
    CurrentProfileIsA2dpOnly,
    /// LE-only device with no GATT Battery Service (out of scope here).
    GattBatteryServiceMissing,
    UnsupportedByCurrentLinuxStack,
    /// macOS did not publish a battery value for this connected device.
    MacOSBatteryUnavailable,
    Unknown,
}

impl HeadsetSnapshot {
    /// Push a backend error.
    pub fn record_error(&mut self, backend: &'static str, err: impl ToString) {
        self.errors.push(BackendError {
            backend: backend.to_string(),
            message: err.to_string(),
        });
    }
}
