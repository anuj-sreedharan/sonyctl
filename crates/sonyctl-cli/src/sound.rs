//! `sonyctl anc` and `sonyctl eq`. These block on the main thread, which is
//! where macOS delivers Bluetooth callbacks.
use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use sonyctl_core::error::validate_mac;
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
            session.set_eq(&capability, preset, args.bands.as_deref())?
        }
    };
    print_eq(&capability, &state);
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
