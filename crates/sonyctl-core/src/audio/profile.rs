use tokio::process::Command;

use crate::error::{Error, Result};
use crate::mac_to_pulse_card;

pub const CARD_PREFIX: &str = "bluez_card.";

/// Switch the bluez_card profile via `pactl`. Profile names look like
/// `a2dp-sink`, `headset-head-unit-msbc`, `off`, etc. — pass exactly the
/// name `pactl list cards` shows.
///
/// Note: PipeWire's auto-switching policy can flip the profile back if an
/// application is actively streaming to the bluez sink. Caller should
/// recheck the snapshot after the call and surface a hint to the user if
/// the requested profile didn't stick.
pub async fn set_card_profile(mac: &str, profile: &str) -> Result<()> {
    let card = mac_to_pulse_card(mac);
    run("pactl", &["set-card-profile", &card, profile]).await
}

async fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let output = Command::new(cmd).args(args).output().await.map_err(|e| Error::Subprocess {
        cmd: cmd.into(),
        message: e.to_string(),
    })?;
    if !output.status.success() {
        return Err(Error::Subprocess {
            cmd: format!("{cmd} {}", args.join(" ")),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(())
}
