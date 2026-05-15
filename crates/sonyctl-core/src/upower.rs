//! UPower D-Bus client. Used as a *cross-check* for BlueZ Battery1.
//! UPower never overrides BlueZ when both report a percentage.

use zbus::{proxy, zvariant::OwnedObjectPath, Connection};

use crate::error::Result;
use crate::model::{BatteryReading, BatterySource, HeadsetSnapshot};

#[proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPower {
    fn enumerate_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower"
)]
trait UpDevice {
    #[zbus(property)]
    fn native_path(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn model(&self) -> zbus::Result<String>;
}

pub struct UpowerClient {
    connection: Connection,
}

impl UpowerClient {
    pub async fn new() -> Result<Self> {
        Ok(Self {
            connection: Connection::system().await?,
        })
    }

    pub async fn enrich(&self, snap: &mut HeadsetSnapshot, mac: &str) {
        if let Err(e) = self.enrich_inner(snap, mac).await {
            snap.record_error("upower", e);
        }
    }

    async fn enrich_inner(&self, snap: &mut HeadsetSnapshot, mac: &str) -> Result<()> {
        let up = UPowerProxy::new(&self.connection).await?;
        let devices = up.enumerate_devices().await?;
        let needle = mac.replace(':', "_").to_lowercase();
        let mac_lower = mac.to_lowercase();
        for path in devices {
            let dev = UpDeviceProxy::builder(&self.connection)
                .path(path.clone())?
                .build()
                .await?;
            let native = dev.native_path().await.unwrap_or_default().to_lowercase();
            if !native.contains(&needle) && !native.contains(&mac_lower) {
                continue;
            }
            // Only fill battery if BlueZ didn't already.
            if snap.battery.is_none() {
                if let Ok(p) = dev.percentage().await {
                    snap.battery = Some(BatteryReading {
                        percent: p.round().clamp(0.0, 100.0) as u8,
                        source: BatterySource::UPower,
                        approximate: false,
                    });
                }
            }
        }
        Ok(())
    }
}
