use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use gtk4::prelude::*;
use sonyctl_core::Watcher;
use sonyctl_mdr::commands::{NcasmState, Session};
use tokio::sync::watch;
use tracing::{info, warn};

const MDR_RFCOMM_CHANNEL: u8 = 9;

mod bridge;
mod tray;
mod ui;

#[derive(Parser, Debug)]
#[command(name = "sonyctl-app", version, about = "Sony WH-1000XM6 desktop monitor")]
struct Cli {
    /// MAC address of the paired headset. If omitted, auto-detects the first
    /// paired Sony WH-/WF-/LinkBuds device on the default adapter.
    #[arg(long)]
    mac: Option<String>,
    /// Skip starting the system tray indicator.
    #[arg(long)]
    no_tray: bool,
    /// GTK application ID. Override only if you run two copies side-by-side.
    #[arg(long, default_value = "io.sevsev9.SonyCtl")]
    app_id: String,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,sonyctl_core=info,sonyctl_app=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();

    // Build a multi-threaded tokio runtime that lives on a dedicated worker
    // thread. GTK's main context runs on the main thread (its own loop).
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let rt = Arc::new(rt);

    // Resolve --mac (explicit) or auto-detect the first paired Sony device.
    let mac = rt
        .block_on(async {
            match cli.mac.clone() {
                Some(m) => anyhow::Ok(m),
                None => {
                    let bluez = sonyctl_core::bluez::BluezClient::new().await?;
                    match bluez.find_default_sony_device().await? {
                        Some(d) => {
                            info!(
                                mac = %d.mac,
                                name = %d.name.as_deref().unwrap_or("?"),
                                "auto-selected paired Sony device"
                            );
                            anyhow::Ok(d.mac)
                        }
                        None => Err(anyhow::anyhow!(
                            "no paired Sony WH-/WF-/LinkBuds device found; pass --mac"
                        )),
                    }
                }
            }
        })
        .map_err(|e: anyhow::Error| anyhow::anyhow!(e))?;

    // Boot the Watcher inside the tokio runtime. Wait for the initial
    // snapshot before continuing so the GUI never starts in an "unknown"
    // state.
    let mac_for_watcher = mac.clone();
    let rt_for_watcher = rt.clone();
    let mac_for_control = mac.clone();
    let (snap_rx, _watch_handle) = rt
        .block_on(async move {
            let watcher = Watcher::new(mac_for_watcher).await?;
            // Cloning the watcher is cheap (Arc inside) — keep one for
            // control commands, hand the other to the event loop.
            let control_clone = watcher.clone();
            let (rx, handle) = watcher.run().await?;
            anyhow::Ok((
                rx,
                (
                    Control::new(control_clone, rt_for_watcher, mac_for_control),
                    handle,
                ),
            ))
        })
        .map_err(|e: anyhow::Error| anyhow::anyhow!(e))?;

    let (control, _watch_handle) = _watch_handle;

    // Run the GTK app on the main thread.
    let gtk_app = gtk4::Application::builder().application_id(&cli.app_id).build();

    // ksni runs on its own thread; ownership transfers into the spawn closure.
    let tray_handle = if cli.no_tray {
        None
    } else {
        Some(tray::start(snap_rx.clone(), control.clone()))
    };

    let snap_for_window = snap_rx.clone();
    let control_for_window = control.clone();
    let mac_for_window = mac.clone();

    gtk_app.connect_activate(move |app| {
        ui::window::build(
            app,
            mac_for_window.clone(),
            snap_for_window.clone(),
            control_for_window.clone(),
        );
    });

    // We already parsed argv with clap. Hand GTK an empty argv so it
    // doesn't try to re-parse `--mac` and friends.
    let exit = gtk_app.run_with_args::<&str>(&[]);
    drop(tray_handle);
    if exit.value() != 0 {
        warn!(exit = exit.value(), "GTK exited non-zero");
    }
    Ok(())
}

#[derive(Clone)]
pub struct Control {
    pub watcher: Watcher,
    pub rt: Arc<tokio::runtime::Runtime>,
    pub mac: String,
    ncasm_tx: watch::Sender<Option<NcasmState>>,
    pub ncasm_rx: watch::Receiver<Option<NcasmState>>,
}

impl Control {
    fn new(watcher: Watcher, rt: Arc<tokio::runtime::Runtime>, mac: String) -> Self {
        let (ncasm_tx, ncasm_rx) = watch::channel(None);
        Self {
            watcher,
            rt,
            mac,
            ncasm_tx,
            ncasm_rx,
        }
    }

    pub fn connect(&self) {
        let watcher = self.watcher.clone();
        self.rt.spawn(async move {
            if let Err(e) = watcher.connect_device().await {
                warn!(error = %e, "Connect failed");
            }
        });
    }

    pub fn disconnect(&self) {
        let watcher = self.watcher.clone();
        self.rt.spawn(async move {
            if let Err(e) = watcher.disconnect_device().await {
                warn!(error = %e, "Disconnect failed");
            }
        });
    }

    pub fn set_profile(&self, profile: String) {
        let watcher = self.watcher.clone();
        self.rt.spawn(async move {
            if let Err(e) = watcher.set_profile(&profile).await {
                warn!(error = %e, profile = %profile, "set_profile failed");
            }
        });
    }

    /// Open an MDR session, read current NCASM state, push to the watch.
    /// Errors are logged and leave the watch value unchanged (so the UI
    /// keeps its last-known state).
    pub fn refresh_ncasm(&self) {
        let mac = self.mac.clone();
        let tx = self.ncasm_tx.clone();
        self.rt.spawn_blocking(move || {
            match Session::open(&mac, MDR_RFCOMM_CHANNEL).and_then(|mut s| s.get_ncasm()) {
                Ok(state) => {
                    info!(?state, "NCASM state refreshed");
                    let _ = tx.send(Some(state));
                }
                Err(e) => warn!(error = %e, "refresh_ncasm failed"),
            }
        });
    }

    /// Open an MDR session, send SET with the requested state, push the
    /// confirmed state from the device's notify reply to the watch.
    pub fn set_ncasm(&self, state: NcasmState) {
        let mac = self.mac.clone();
        let tx = self.ncasm_tx.clone();
        self.rt.spawn_blocking(move || {
            match Session::open(&mac, MDR_RFCOMM_CHANNEL).and_then(|mut s| s.set_ncasm(state)) {
                Ok(confirmed) => {
                    info!(?confirmed, "NCASM state set");
                    let _ = tx.send(Some(confirmed));
                }
                Err(e) => warn!(error = %e, ?state, "set_ncasm failed"),
            }
        });
    }
}

pub type SnapshotRx = watch::Receiver<sonyctl_core::HeadsetSnapshot>;
pub type NcasmRx = watch::Receiver<Option<NcasmState>>;
