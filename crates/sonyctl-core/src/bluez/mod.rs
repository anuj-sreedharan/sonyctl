//! BlueZ D-Bus client.
//!
//! All public methods take `&self` and are cheap to call repeatedly — the
//! underlying `zbus::Connection` is reused.

pub mod adapter;
pub mod battery;
pub mod device;
pub mod proxies;

use zbus::{zvariant::OwnedObjectPath, Connection};

use crate::error::{validate_mac, Result};
use crate::mac_to_path;
use crate::model::{AdapterContext, HeadsetSnapshot, Profile};

pub use proxies::{
    Battery1Proxy, Device1Proxy, InterfaceProps, ManagedObjects, ObjectManagerProxy,
};

/// Default adapter path. We don't currently support multi-adapter hosts.
pub const DEFAULT_ADAPTER: &str = "/org/bluez/hci0";

/// Reusable BlueZ client.
#[derive(Clone)]
pub struct BluezClient {
    connection: Connection,
    adapter_path: String,
}

impl BluezClient {
    /// Open a system-bus connection.
    pub async fn new() -> Result<Self> {
        Self::with_adapter(DEFAULT_ADAPTER).await
    }

    pub async fn with_adapter(adapter_path: impl Into<String>) -> Result<Self> {
        let connection = Connection::system().await?;
        Ok(Self {
            connection,
            adapter_path: adapter_path.into(),
        })
    }

    pub fn adapter_path(&self) -> &str {
        &self.adapter_path
    }

    /// The full BlueZ device path for a MAC.
    pub fn device_path(&self, mac: &str) -> Result<String> {
        validate_mac(mac)?;
        Ok(mac_to_path(&self.adapter_path, mac))
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Walk `org.freedesktop.DBus.ObjectManager.GetManagedObjects` once.
    pub async fn managed_objects(&self) -> Result<ManagedObjects> {
        let om = ObjectManagerProxy::new(&self.connection).await?;
        Ok(om.get_managed_objects().await?)
    }

    /// Populate `snap` from BlueZ. Captures backend errors on the snapshot
    /// rather than propagating, so a missing device doesn't blow up the
    /// orchestrator.
    pub async fn enrich(&self, snap: &mut HeadsetSnapshot) {
        let objects = match self.managed_objects().await {
            Ok(o) => o,
            Err(e) => {
                snap.record_error("bluez", e);
                return;
            }
        };

        // Adapter context.
        if let Ok(adapter_path) = OwnedObjectPath::try_from(self.adapter_path.as_str()) {
            if let Some(ifaces) = objects.get(&adapter_path) {
                snap.adapter = AdapterContext {
                    battery_provider_manager_present: ifaces
                        .contains_key("org.bluez.BatteryProviderManager1"),
                    experimental_features: ifaces
                        .get("org.bluez.Adapter1")
                        .and_then(|p| p.get("ExperimentalFeatures"))
                        .and_then(|v| <Vec<String>>::try_from(v.clone()).ok())
                        .unwrap_or_default(),
                    adapter_path: Some(self.adapter_path.clone()),
                    adapter_address: ifaces
                        .get("org.bluez.Adapter1")
                        .and_then(|p| p.get("Address"))
                        .and_then(|v| String::try_from(v.clone()).ok()),
                };
            }
        }

        // Device props.
        if let Ok(device_path) = OwnedObjectPath::try_from(snap.object_path.as_str()) {
            if let Some(ifaces) = objects.get(&device_path) {
                if let Some(dev) = ifaces.get("org.bluez.Device1") {
                    device::populate(snap, dev);
                }
                // Battery1 may exist as a sibling interface on the same path.
                if let Some(b) = ifaces.get("org.bluez.Battery1") {
                    battery::populate(snap, b);
                }
            }
        }
    }

    /// Available pactl profiles for the device's bluez_card. We do NOT speak
    /// PipeWire here — the audio backend fills that in.
    pub fn build_profile_list_skeleton(_snap: &HeadsetSnapshot) -> Vec<Profile> {
        Vec::new()
    }

    /// Walk paired devices and pick the most likely Sony headset.
    /// Preference order: WH-1000XM* > other WH-/WF-/LinkBuds. Returns
    /// `None` if no paired Sony-family device is registered.
    pub async fn find_default_sony_device(&self) -> Result<Option<DeviceCandidate>> {
        let objects = self.managed_objects().await?;
        let prefix = format!("{}/dev_", self.adapter_path);
        let mut candidates: Vec<DeviceCandidate> = Vec::new();
        for (path, ifaces) in objects.iter() {
            if !path.as_str().starts_with(&prefix) {
                continue;
            }
            let Some(dev) = ifaces.get("org.bluez.Device1") else {
                continue;
            };
            let paired = dev
                .get("Paired")
                .and_then(|v| bool::try_from(v.clone()).ok())
                .unwrap_or(false);
            if !paired {
                continue;
            }
            let Some(address) = dev
                .get("Address")
                .and_then(|v| String::try_from(v.clone()).ok())
            else {
                continue;
            };
            let name = dev
                .get("Name")
                .and_then(|v| String::try_from(v.clone()).ok());
            candidates.push(DeviceCandidate {
                mac: address,
                name,
            });
        }
        candidates.retain(|c| {
            let n = c.name.as_deref().unwrap_or("");
            n.starts_with("WH-") || n.starts_with("WF-") || n.starts_with("LinkBuds")
        });
        candidates.sort_by_key(|c| {
            let n = c.name.as_deref().unwrap_or("");
            if n.starts_with("WH-1000XM") {
                0
            } else {
                1
            }
        });
        Ok(candidates.into_iter().next())
    }
}

/// A paired BlueZ device that might be a Sony headset.
#[derive(Debug, Clone)]
pub struct DeviceCandidate {
    pub mac: String,
    pub name: Option<String>,
}
