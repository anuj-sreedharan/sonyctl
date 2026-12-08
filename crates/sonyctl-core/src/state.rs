//! Orchestrator. Wires every backend into a single `tokio::sync::watch`
//! channel that consumers (CLI watch, GUI) subscribe to.
//!
//! D-Bus events drive re-snapshots; an idle poll interval acts as a safety
//! net for missed signals or for backends without a signal channel
//! (PipeWire is the typical case).

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::{watch, Mutex};
use tracing::{debug, warn};

use crate::audio::PipewireProbe;
use crate::bluez::proxies::ObjectManagerProxy;
use crate::bluez::BluezClient;
use crate::diagnose;
use crate::error::Result;
use crate::model::HeadsetSnapshot;
use crate::upower::UpowerClient;

/// How often to re-snapshot if no D-Bus signal arrived.
const IDLE_POLL: Duration = Duration::from_secs(20);

/// Delay between an incoming signal and the actual re-snapshot. Coalesces
/// bursts of `PropertiesChanged` updates that BlueZ tends to emit in pairs.
const COALESCE: Duration = Duration::from_millis(150);

#[derive(Clone)]
pub struct Watcher {
    inner: Arc<Inner>,
}

struct Inner {
    bluez: BluezClient,
    upower: UpowerClient,
    pipewire: PipewireProbe,
    mac: String,
    /// Cached most-recent snapshot (also pushed into the watch channel).
    last: Mutex<HeadsetSnapshot>,
}

impl Watcher {
    pub async fn new(mac: impl Into<String>) -> Result<Self> {
        let mac = mac.into();
        let bluez = BluezClient::new().await?;
        let upower = UpowerClient::new().await?;
        let pipewire = PipewireProbe::new();

        let device_path = bluez.device_path(&mac)?;
        let last = Mutex::new(HeadsetSnapshot::new(device_path));

        Ok(Self {
            inner: Arc::new(Inner {
                bluez,
                upower,
                pipewire,
                mac,
                last,
            }),
        })
    }

    pub fn mac(&self) -> &str {
        &self.inner.mac
    }

    /// Take a fresh snapshot. Cheap to call repeatedly.
    pub async fn snapshot(&self) -> HeadsetSnapshot {
        let device_path = self
            .inner
            .bluez
            .device_path(&self.inner.mac)
            .unwrap_or_else(|_| String::new());
        let mut snap = HeadsetSnapshot::new(device_path);
        self.inner.bluez.enrich(&mut snap).await;
        self.inner.upower.enrich(&mut snap, &self.inner.mac).await;
        self.inner
            .pipewire
            .enrich(&mut snap, &self.inner.mac)
            .await;
        snap.battery_diagnosis = diagnose::diagnose(&snap);
        *self.inner.last.lock().await = snap.clone();
        snap
    }

    /// Latest cached snapshot without doing any I/O.
    pub async fn last(&self) -> HeadsetSnapshot {
        self.inner.last.lock().await.clone()
    }

    /// Spawn the long-running event loop and return a watch receiver. The
    /// task lives until every receiver is dropped; the join handle is
    /// returned so the caller can abort explicitly.
    pub async fn run(
        self,
    ) -> Result<(watch::Receiver<HeadsetSnapshot>, tokio::task::JoinHandle<()>)> {
        self.run_with_interval(IDLE_POLL).await
    }

    pub async fn run_with_interval(
        self,
        interval: Duration,
    ) -> Result<(watch::Receiver<HeadsetSnapshot>, tokio::task::JoinHandle<()>)> {
        if interval.is_zero() {
            return Err(crate::Error::Unsupported("poll interval must be greater than zero"));
        }
        let initial = self.snapshot().await;
        let (tx, rx) = watch::channel(initial);

        let handle = tokio::spawn(async move {
            if let Err(e) = self.event_loop(tx, interval).await {
                warn!(error = %e, "watcher event loop ended");
            }
        });

        Ok((rx, handle))
    }

    async fn event_loop(self, tx: watch::Sender<HeadsetSnapshot>, interval: Duration) -> Result<()> {
        // Subscribe to two streams from BlueZ ObjectManager: InterfacesAdded
        // and InterfacesRemoved. Together with an idle poll, this catches
        // device + Battery1 + adapter changes without explicit per-path
        // PropertiesChanged subscriptions (which would require a proxy per
        // path — more code, no information gain for this app).
        let om = ObjectManagerProxy::new(self.inner.bluez.connection()).await?;
        let mut added = om.receive_interfaces_added().await?;
        let mut removed = om.receive_interfaces_removed().await?;

        let mac = self.inner.mac.clone();
        let device_path = self.inner.bluez.device_path(&mac)?;
        let adapter_path = self.inner.bluez.adapter_path().to_string();

        loop {
            tokio::select! {
                Some(sig) = added.next() => {
                    let p = sig.args().map(|a| a.path.to_string()).unwrap_or_default();
                    if p == device_path || p.starts_with(&device_path) || p == adapter_path {
                        debug!(path = %p, "InterfacesAdded → resnap");
                        tokio::time::sleep(COALESCE).await;
                        let snap = self.snapshot().await;
                        let _ = tx.send(snap);
                    }
                }
                Some(sig) = removed.next() => {
                    let p = sig.args().map(|a| a.path.to_string()).unwrap_or_default();
                    if p == device_path || p.starts_with(&device_path) || p == adapter_path {
                        debug!(path = %p, "InterfacesRemoved → resnap");
                        tokio::time::sleep(COALESCE).await;
                        let snap = self.snapshot().await;
                        let _ = tx.send(snap);
                    }
                }
                _ = tokio::time::sleep(interval) => {
                    let snap = self.snapshot().await;
                    let _ = tx.send(snap);
                }
                else => {
                    // All signal streams ended. Treat as fatal.
                    return Ok(());
                }
            }

            if tx.is_closed() {
                return Ok(());
            }
        }
    }
}

/// Tier-A control operations exposed alongside the watcher.
impl Watcher {
    pub async fn connect_device(&self) -> Result<()> {
        let path = self.inner.bluez.device_path(&self.inner.mac)?;
        crate::bluez::device::connect(self.inner.bluez.connection(), &path).await
    }

    pub async fn disconnect_device(&self) -> Result<()> {
        let path = self.inner.bluez.device_path(&self.inner.mac)?;
        crate::bluez::device::disconnect(self.inner.bluez.connection(), &path).await
    }

    pub async fn set_profile(&self, profile: &str) -> Result<()> {
        crate::audio::profile::set_card_profile(&self.inner.mac, profile).await
    }
}
