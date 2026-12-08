//! AppKit owns the main thread; the watcher owns a Tokio worker thread.
use std::ffi::{c_char, CString};
use std::sync::OnceLock;

use anyhow::{Context, Result};
use clap::Parser;
use sonyctl_core::Watcher;
use tokio::sync::mpsc;

#[derive(Parser)]
#[command(name = "sonyctl-app", version, about = "Sony headset menu bar monitor")]
struct Cli {
    /// Bluetooth address; defaults to the first paired Sony headset.
    #[arg(long)]
    mac: Option<String>,
}

static ACTIONS: OnceLock<mpsc::UnboundedSender<i32>> = OnceLock::new();

extern "C" {
    fn sonyctl_app_run(action: extern "C" fn(i32));
    fn sonyctl_app_error(message: *const c_char);
    fn sonyctl_app_update(json: *const c_char);
}

extern "C" fn action(value: i32) {
    if let Some(tx) = ACTIONS.get() {
        let _ = tx.send(value);
    }
}

fn update(value: serde_json::Value) {
    // JSON escapes any embedded NUL characters.
    if let Ok(json) = CString::new(value.to_string()) {
        // The native function copies the string before returning and dispatches
        // all AppKit work to the main queue.
        unsafe { sonyctl_app_update(json.as_ptr()) };
    }
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    let rt = tokio::runtime::Runtime::new()?;
    let watcher = rt.block_on(async {
        let mac = match cli.mac {
            Some(mac) => mac,
            None => sonyctl_core::macos::find_default_sony_device().await?
                .context("No paired Sony headset found. Pair it in System Settings > Bluetooth, or pass --mac")?.mac,
        };
        Ok::<_, anyhow::Error>(Watcher::new(mac).await?)
    })?;
    let (tx, mut actions) = mpsc::unbounded_channel();
    ACTIONS
        .set(tx)
        .map_err(|_| anyhow::anyhow!("application already running"))?;
    let task = rt.spawn(async move {
        let (mut snapshots, handle) = match watcher.clone().run().await {
            Ok(value) => value,
            Err(error) => {
                update(serde_json::json!({"error": error.to_string()}));
                return;
            }
        };
        update(serde_json::json!({"snapshot": snapshots.borrow().clone()}));
        loop {
            tokio::select! {
                changed = snapshots.changed() => {
                    if changed.is_err() { break; }
                    update(serde_json::json!({"snapshot": snapshots.borrow_and_update().clone()}));
                }
                Some(command) = actions.recv() => {
                    let result = match command {
                        1 => watcher.connect_device().await,
                        2 => watcher.disconnect_device().await,
                        _ => continue,
                    };
                    update(match result {
                        Ok(()) => serde_json::json!({"message": "Connection request completed. Waiting for status…"}),
                        Err(error) => serde_json::json!({"error": error.to_string()}),
                    });
                }
            }
        }
        handle.abort();
    });
    // AppKit must run on the process's main thread.
    unsafe { sonyctl_app_run(action) };
    task.abort();
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    Ok(())
}

/// Finder launches have no terminal, so startup failures must remain visible.
pub fn show_error(message: &str) {
    if let Ok(message) = CString::new(message.replace('\0', "")) {
        unsafe { sonyctl_app_error(message.as_ptr()) };
    }
}
