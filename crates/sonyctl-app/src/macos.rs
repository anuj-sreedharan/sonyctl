//! AppKit owns the main thread; the watcher owns a Tokio worker thread.
use std::ffi::{c_char, CStr, CString};
use std::sync::OnceLock;

use anyhow::{Context, Result};
use clap::Parser;
use serde::Deserialize;
use serde_json::{json, Value};
use sonyctl_core::Watcher;
use sonyctl_mdr::commands::{AncMode, NcasmState};
use sonyctl_mdr::eq::EqPreset;
use tokio::sync::mpsc;

use crate::sound::{Command, Sound, SoundState, Update};

#[derive(Parser)]
#[command(name = "sonyctl-app", version, about = "Sony headset menu bar monitor")]
struct Cli {
    /// Bluetooth address; defaults to the first paired Sony headset.
    #[arg(long)]
    mac: Option<String>,
}

/// User actions sent by `macos.m` as JSON.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Action {
    Connect,
    Disconnect,
    Refresh,
    Anc {
        mode: String,
        level: u8,
        voice: bool,
        auto: bool,
    },
    Preset {
        id: u8,
    },
    Bands {
        id: u8,
        bands: Vec<i8>,
    },
}

impl Action {
    /// The sound command for this action, or None for connection actions.
    fn sound(&self) -> Option<Command> {
        Some(match self {
            Self::Connect | Self::Disconnect => return None,
            Self::Refresh => Command::Refresh,
            Self::Anc {
                mode,
                level,
                voice,
                auto,
            } => Command::SetNcasm(NcasmState {
                mode: match mode.as_str() {
                    "nc" => AncMode::NoiseCancelling,
                    "ambient" => AncMode::AmbientSound,
                    _ => AncMode::Off,
                },
                voice_passthrough: *voice,
                ambient_level: *level,
                auto_ambient: *auto,
            }),
            Self::Preset { id } => Command::SelectPreset(EqPreset(*id)),
            Self::Bands { id, bands } => Command::SetBands(EqPreset(*id), bands.clone()),
        })
    }
}

static ACTIONS: OnceLock<mpsc::UnboundedSender<Action>> = OnceLock::new();

extern "C" {
    fn sonyctl_app_run(action: extern "C" fn(*const c_char));
    fn sonyctl_app_error(message: *const c_char);
    fn sonyctl_app_update(json: *const c_char);
}

extern "C" fn action(json: *const c_char) {
    // SAFETY: AppKit passes a NUL-terminated string valid for this call.
    let json = unsafe { CStr::from_ptr(json) };
    match serde_json::from_slice(json.to_bytes()) {
        Ok(action) => {
            if let Some(tx) = ACTIONS.get() {
                let _ = tx.send(action);
            }
        }
        Err(error) => tracing::warn!(%error, "ignoring malformed menu action"),
    }
}

fn update(value: Value) {
    // JSON escapes any embedded NUL characters.
    if let Ok(json) = CString::new(value.to_string()) {
        // The native function copies the string before returning and dispatches
        // all AppKit work to the main queue.
        unsafe { sonyctl_app_update(json.as_ptr()) };
    }
}

fn sound_json(state: &SoundState) -> Value {
    json!({
        "mode": match state.ncasm.mode {
            AncMode::Off => "off",
            AncMode::NoiseCancelling => "nc",
            AncMode::AmbientSound => "ambient",
        },
        "level": state.ncasm.ambient_level,
        "voice": state.ncasm.voice_passthrough,
        "auto": state.ncasm.auto_ambient,
        "eq": state.eq.as_ref().map(|(capability, eq)| json!({
            "preset": eq.preset.0,
            "name": eq.preset.to_string(),
            "custom": eq.preset.is_custom(),
            "bands": eq.bands,
            "limit": capability.limit,
            "frequencies": capability.frequencies,
            "presets": capability.presets.iter()
                .map(|p| json!({"id": p.0, "name": p.to_string()}))
                .collect::<Vec<_>>(),
        })),
    })
}

fn update_sound(result: Update) {
    update(json!({
        "sound": result.state.as_ref().map(sound_json),
        "soundError": result.error,
    }));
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
    let sound = Sound::start(watcher.mac().to_owned(), update_sound)?;
    let (tx, mut actions) = mpsc::unbounded_channel();
    ACTIONS
        .set(tx)
        .map_err(|_| anyhow::anyhow!("application already running"))?;
    let task = rt.spawn(async move {
        let (mut snapshots, handle) = match watcher.clone().run().await {
            Ok(value) => value,
            Err(error) => {
                update(json!({"error": error.to_string()}));
                return;
            }
        };
        let mut connected = false;
        let mut publish = |snapshot: sonyctl_core::HeadsetSnapshot| {
            // Load sound settings as soon as the headset connects.
            let now = snapshot.connected == Some(true);
            if now && !connected {
                sound.send(Command::Refresh);
            }
            connected = now;
            update(json!({ "snapshot": snapshot }));
        };
        publish(snapshots.borrow_and_update().clone());
        loop {
            tokio::select! {
                changed = snapshots.changed() => {
                    if changed.is_err() { break; }
                    publish(snapshots.borrow_and_update().clone());
                }
                Some(action) = actions.recv() => {
                    if let Some(command) = action.sound() {
                        sound.send(command);
                        continue;
                    }
                    let result = match action {
                        Action::Connect => watcher.connect_device().await,
                        _ => watcher.disconnect_device().await,
                    };
                    update(match result {
                        Ok(()) => json!({"message": "Connection request completed. Waiting for status…"}),
                        Err(error) => json!({"error": error.to_string()}),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_actions_map_to_sound_commands() {
        let parse = |json| serde_json::from_str::<Action>(json).unwrap().sound();
        assert_eq!(parse(r#"{"action":"connect"}"#), None);
        assert_eq!(parse(r#"{"action":"refresh"}"#), Some(Command::Refresh));
        assert_eq!(
            parse(r#"{"action":"anc","mode":"ambient","level":7,"voice":true,"auto":false}"#),
            Some(Command::SetNcasm(NcasmState {
                mode: AncMode::AmbientSound,
                voice_passthrough: true,
                ambient_level: 7,
                auto_ambient: false,
            }))
        );
        assert_eq!(
            parse(r#"{"action":"bands","id":160,"bands":[-6,0,6]}"#),
            Some(Command::SetBands(EqPreset(0xa0), vec![-6, 0, 6]))
        );
    }
}
