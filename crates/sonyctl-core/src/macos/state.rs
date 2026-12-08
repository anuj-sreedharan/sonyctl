use crate::{error::validate_mac, macos, BatteryDiagnosis, Error, HeadsetSnapshot, Result};
use std::{sync::Arc, time::Duration};
use tokio::sync::{watch, Mutex};

#[derive(Clone)]
pub struct Watcher {
    mac: String,
    last: Arc<Mutex<HeadsetSnapshot>>,
}

impl Watcher {
    pub async fn new(mac: impl Into<String>) -> Result<Self> {
        let mac = mac.into();
        validate_mac(&mac)?;
        let mac = mac.to_ascii_uppercase();
        let last = Arc::new(Mutex::new(HeadsetSnapshot::new(format!("macos://{mac}"))));
        Ok(Self { mac, last })
    }

    pub fn mac(&self) -> &str {
        &self.mac
    }

    pub async fn snapshot(&self) -> HeadsetSnapshot {
        let mut snap = HeadsetSnapshot::new(format!("macos://{}", self.mac));
        snap.address = Some(self.mac.clone());
        let mut unique_name = None;
        match macos::list_devices().await {
            Ok(devices) => {
                unique_name = macos::power::unique_name(&devices, &self.mac);
                match devices
                    .into_iter()
                    .find(|d| d.address.as_deref() == Some(&self.mac))
                {
                    Some(device) => snap = device,
                    None => {
                        snap.record_error("IOBluetooth", Error::DeviceNotFound(self.mac.clone()))
                    }
                }
            }
            Err(e) => snap.record_error("IOBluetooth", e),
        }
        if snap.connected == Some(true) {
            match macos::battery(&self.mac, unique_name.as_deref()).await {
                Ok(reading) => snap.battery = reading,
                Err(e) => snap.record_error("macOS battery", e),
            }
        }
        snap.battery_diagnosis = if snap.battery.is_some() {
            BatteryDiagnosis::Available
        } else if snap.connected == Some(false) {
            BatteryDiagnosis::DeviceDisconnected
        } else if snap.connected == Some(true) {
            BatteryDiagnosis::MacOSBatteryUnavailable
        } else {
            BatteryDiagnosis::Unknown
        };
        *self.last.lock().await = snap.clone();
        snap
    }

    pub async fn last(&self) -> HeadsetSnapshot {
        self.last.lock().await.clone()
    }

    pub async fn run(
        self,
    ) -> Result<(
        watch::Receiver<HeadsetSnapshot>,
        tokio::task::JoinHandle<()>,
    )> {
        self.run_with_interval(Duration::from_secs(20)).await
    }

    pub async fn run_with_interval(
        self,
        interval: Duration,
    ) -> Result<(
        watch::Receiver<HeadsetSnapshot>,
        tokio::task::JoinHandle<()>,
    )> {
        if interval.is_zero() {
            return Err(Error::Unsupported(
                "poll interval must be greater than zero",
            ));
        }
        let (tx, rx) = watch::channel(self.snapshot().await);
        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tx.closed() => break,
                    _ = tokio::time::sleep(interval) => {
                        // Dropping all receivers also cancels an in-flight profiler subprocess.
                        tokio::select! {
                            _ = tx.closed() => break,
                            snap = self.snapshot() => { if tx.send(snap).is_err() { break; } }
                        }
                    }
                }
            }
        });
        Ok((rx, handle))
    }

    pub async fn connect_device(&self) -> Result<()> {
        macos::connection(&self.mac, true).await
    }
    pub async fn disconnect_device(&self) -> Result<()> {
        macos::connection(&self.mac, false).await
    }
    pub async fn set_profile(&self, _profile: &str) -> Result<()> {
        Err(Error::Unsupported("macOS selects Bluetooth audio profiles automatically; choose input/output devices in System Settings > Sound"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn validates_addresses_before_native_io() {
        assert!(matches!(
            Watcher::new("bad").await,
            Err(Error::InvalidMac(_))
        ));
        let watcher = Watcher::new("aa:bb:cc:dd:ee:ff").await.unwrap();
        assert_eq!(watcher.mac(), "AA:BB:CC:DD:EE:FF");
        assert!(matches!(
            watcher.set_profile("a2dp-sink").await,
            Err(Error::Unsupported(_))
        ));
        assert!(watcher.run_with_interval(Duration::ZERO).await.is_err());
    }
}
