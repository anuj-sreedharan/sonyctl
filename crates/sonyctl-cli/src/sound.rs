//! `sonyctl anc`, `eq`, and the other sound commands. These block on the main thread, which is
//! where macOS delivers Bluetooth callbacks.
use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use sonyctl_core::error::validate_mac;
use sonyctl_mdr::autoeq;
use sonyctl_mdr::commands::{AncMode, NcasmState, Session, MDR_RFCOMM_CHANNEL};
use sonyctl_mdr::eq::{EqCapability, EqState};

#[derive(ValueEnum, Clone, Copy, Debug)]
enum Mode {
    Off,
    /// Noise cancelling.
    Nc,
    Ambient,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
enum Toggle {
    On,
    Off,
}

#[derive(Args, Debug)]
pub struct AncArgs {
    #[arg(long)]
    mac: String,
    /// New mode; with no mode or options, print the current state.
    mode: Option<Mode>,
    /// Ambient sound level.
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=20))]
    level: Option<u8>,
    /// Let voices through in ambient mode.
    #[arg(long)]
    voice: Option<Toggle>,
    /// Adjust ambient sound automatically.
    #[arg(long)]
    auto: Option<Toggle>,
}

#[derive(Args, Debug)]
pub struct EqArgs {
    #[arg(long)]
    mac: String,
    /// Preset name, e.g. `clear` or `"custom 1"`; omit to print the current state.
    preset: Option<String>,
    /// Comma-separated band levels, low to high, stored in the custom preset.
    #[arg(
        long,
        requires = "preset",
        value_delimiter = ',',
        allow_hyphen_values = true
    )]
    bands: Option<Vec<i8>>,
    /// Store an AutoEq curve in the custom preset: harman, harman-bass,
    /// harman-light, neutral, harman-super-review, harman-average, or the path
    /// of an AutoEq FixedBandEQ.txt file.
    #[arg(long, requires = "preset", conflicts_with = "bands")]
    autoeq: Option<String>,
}

fn autoeq_bands(value: &str) -> Result<Vec<i8>> {
    if let Some(profile) = autoeq::PROFILES.iter().find(|p| p.id == value) {
        return Ok(profile.bands.to_vec());
    }
    let text = std::fs::read_to_string(value)
        .with_context(|| format!("{value:?} is not a built-in AutoEq profile or readable file"))?;
    Ok(autoeq::parse(&text)?.to_vec())
}

#[derive(Args, Debug)]
pub struct DevicesArgs {
    #[arg(long)]
    mac: String,
    /// Play audio from this connected device (name or address).
    #[arg(long, value_name = "DEVICE")]
    switch: Option<String>,
}

#[derive(Args, Debug)]
pub struct DseeArgs {
    #[arg(long)]
    mac: String,
    /// Omit to print the current state.
    state: Option<Toggle>,
}

#[derive(Args, Debug)]
pub struct SidetoneArgs {
    #[arg(long)]
    mac: String,
    /// Omit to print the current state.
    state: Option<Toggle>,
}

fn open(mac: &str) -> Result<Session> {
    validate_mac(mac)?;
    Ok(Session::open(mac, MDR_RFCOMM_CHANNEL)?)
}

impl AncArgs {
    fn apply(&self, mut state: NcasmState) -> NcasmState {
        if let Some(mode) = self.mode {
            state.mode = match mode {
                Mode::Off => AncMode::Off,
                Mode::Nc => AncMode::NoiseCancelling,
                Mode::Ambient => AncMode::AmbientSound,
            };
        }
        state.ambient_level = self.level.unwrap_or(state.ambient_level);
        state.voice_passthrough = self
            .voice
            .map_or(state.voice_passthrough, |t| t == Toggle::On);
        state.auto_ambient = self.auto.map_or(state.auto_ambient, |t| t == Toggle::On);
        state
    }
}

pub fn anc(args: AncArgs) -> Result<()> {
    let mut session = open(&args.mac)?;
    let current = session.get_ncasm()?;
    let wanted = args.apply(current);
    let state = if wanted == current {
        current
    } else {
        session.set_ncasm(wanted)?
    };
    let on_off = |on| if on { "on" } else { "off" };
    println!(
        "Mode:           {}",
        match state.mode {
            AncMode::Off => "Off",
            AncMode::NoiseCancelling => "Noise cancelling",
            AncMode::AmbientSound => "Ambient sound",
        }
    );
    println!("Ambient level:  {}", state.ambient_level);
    println!("Focus on voice: {}", on_off(state.voice_passthrough));
    println!("Auto ambient:   {}", on_off(state.auto_ambient));
    Ok(())
}

pub fn eq(args: EqArgs) -> Result<()> {
    let bands = match &args.autoeq {
        Some(value) => Some(autoeq_bands(value)?),
        None => args.bands,
    };
    let mut session = open(&args.mac)?;
    let capability = session.eq_capability()?;
    let state = match &args.preset {
        None => session.get_eq(&capability)?,
        Some(name) => {
            let preset = *capability
                .presets
                .iter()
                .find(|p| p.to_string().eq_ignore_ascii_case(name.trim()))
                .with_context(|| {
                    format!(
                        "unknown preset {name:?}; choose from {}",
                        names(&capability)
                    )
                })?;
            if bands.is_some() && preset.is_custom() {
                // Show what is about to be overwritten so it can be restored.
                let old = session.set_eq(&capability, preset, None)?.bands;
                let old: Vec<String> = old.iter().map(ToString::to_string).collect();
                println!("Replacing: --bands={}", old.join(","));
            }
            session.set_eq(&capability, preset, bands.as_deref())?
        }
    };
    print_eq(&capability, &state);
    Ok(())
}

pub fn devices(args: DevicesArgs) -> Result<()> {
    let mut session = open(&args.mac)?;
    let mut devices = session.devices()?;
    if let Some(wanted) = &args.switch {
        let target = devices
            .iter()
            .find(|d| d.name == *wanted || d.address.eq_ignore_ascii_case(wanted))
            .with_context(|| format!("no paired device named {wanted:?}"))?;
        anyhow::ensure!(
            target.connected,
            "{} is not connected to the headset",
            target.name
        );
        if !target.playing {
            session.switch_to(target)?;
            devices = session.devices()?;
        }
    }
    println!("Codec: {}", session.codec()?.unwrap_or("unknown"));
    for device in devices {
        let status = match (device.playing, device.connected) {
            (true, _) => "playing",
            (_, true) => "connected",
            _ => "paired",
        };
        println!("{}\t{status}\t{}", device.address, device.name);
    }
    Ok(())
}

pub fn dsee(args: DseeArgs) -> Result<()> {
    let mut session = open(&args.mac)?;
    let mut dsee = session.dsee()?;
    if let Some(wanted) = args.state.map(|t| t == Toggle::On) {
        if dsee.enabled != wanted {
            session.set_dsee(wanted)?;
            dsee = session.dsee()?;
        }
    }
    let state = match (dsee.enabled, dsee.active) {
        (false, _) => "off",
        (true, true) => "on, active",
        (true, false) => "on, not active for the current audio",
    };
    println!("{}: {state}", dsee.name);
    Ok(())
}

pub fn sidetone(args: SidetoneArgs) -> Result<()> {
    let mut session = open(&args.mac)?;
    let mut sidetone = session.sidetone()?;
    if let Some(wanted) = args.state.map(|t| t == Toggle::On) {
        if sidetone.enabled != wanted {
            session.set_sidetone(wanted)?;
            sidetone = session.sidetone()?;
        }
    }
    let state = if sidetone.enabled { "on" } else { "off" };
    println!("Capture voice during calls: {state}");
    Ok(())
}

fn names(capability: &EqCapability) -> String {
    let names: Vec<String> = capability.presets.iter().map(ToString::to_string).collect();
    names.join(", ")
}

fn print_eq(capability: &EqCapability, state: &EqState) {
    println!("Preset:    {}", state.preset);
    println!("Available: {}", names(capability));
    for (hz, band) in capability.frequencies.iter().zip(&state.bands) {
        println!("{hz:>6} Hz  {band:+}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoeq_accepts_built_in_ids_and_rejects_unknown_names() {
        for profile in autoeq::PROFILES {
            assert_eq!(autoeq_bands(profile.id).unwrap(), profile.bands);
        }
        assert!(autoeq_bands("no-such-profile").is_err());
    }

    #[test]
    fn options_change_only_what_was_asked_for() {
        let current = NcasmState {
            mode: AncMode::AmbientSound,
            voice_passthrough: true,
            ambient_level: 7,
            auto_ambient: true,
        };
        let mut args = AncArgs {
            mac: String::new(),
            mode: None,
            level: None,
            voice: None,
            auto: None,
        };
        assert_eq!(args.apply(current), current);
        args.mode = Some(Mode::Nc);
        args.auto = Some(Toggle::Off);
        let expected = NcasmState {
            mode: AncMode::NoiseCancelling,
            auto_ambient: false,
            ..current
        };
        assert_eq!(args.apply(current), expected);
    }
}
