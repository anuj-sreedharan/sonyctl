use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use sonyctl_core::Watcher;

mod render;
mod sound;

#[derive(Parser, Debug)]
#[command(
    name = "sonyctl",
    version,
    about = "Bluetooth headset monitor & controller"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let (num, unit) = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|i| s.split_at(i))
        .unwrap_or((s, "s"));
    let n: f64 = num
        .parse()
        .map_err(|e: std::num::ParseFloatError| e.to_string())?;
    let seconds = match unit {
        "ms" => n / 1000.0,
        "" | "s" => n,
        "m" => n * 60.0,
        "h" => n * 3600.0,
        other => return Err(format!("unknown unit: {other}")),
    };
    let duration = Duration::try_from_secs_f64(seconds)
        .map_err(|_| "interval must be a finite, positive duration".to_string())?;
    if duration.is_zero() {
        return Err("interval must be greater than zero".into());
    }
    Ok(duration)
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum Format {
    Human,
    Json,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// One-shot snapshot, then exit.
    Probe {
        #[arg(long)]
        mac: String,
        #[arg(long, value_enum, default_value_t = Format::Human)]
        format: Format,
    },
    /// Long-running watch — re-renders on every event.
    Watch {
        #[arg(long)]
        mac: String,
        #[arg(long, value_enum, default_value_t = Format::Human)]
        format: Format,
        /// Idle poll interval (overrides default 20s).
        #[arg(long, value_parser = parse_duration)]
        interval: Option<Duration>,
    },
    /// Walk the diagnosis tree.
    Explain {
        #[arg(long)]
        mac: String,
    },
    /// List known Bluetooth audio devices.
    List,
    /// Connect the headset.
    Connect {
        #[arg(long)]
        mac: String,
    },
    /// Disconnect the headset.
    Disconnect {
        #[arg(long)]
        mac: String,
    },
    /// Switch the audio profile (Linux only; e.g. `headset-head-unit-msbc`).
    SetProfile {
        #[arg(long)]
        mac: String,
        profile: String,
    },
    /// Show or change noise cancelling / ambient sound.
    Anc(sound::AncArgs),
    /// Show or change the equalizer.
    Eq(sound::EqArgs),
    /// Show or change DSEE upscaling.
    Dsee(sound::DseeArgs),
    /// Show or change whether you hear your own voice during calls
    /// (sidetone; "Capture Voice During a Phone Call" in Sound Connect).
    Sidetone(sound::SidetoneArgs),
    /// Show the codec and the devices paired with the headset, or switch
    /// playback between connected ones.
    Devices(sound::DevicesArgs),
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,sonyctl_core=info,sonyctl=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Probe { mac, format } => {
            let w = Watcher::new(mac).await?;
            let snap = w.snapshot().await;
            match format {
                Format::Human => render::human(&snap),
                Format::Json => println!("{}", serde_json::to_string(&snap)?),
            }
        }
        Command::Watch {
            mac,
            format,
            interval,
        } => {
            let w = Watcher::new(mac).await?;
            let (mut rx, handle) = match interval {
                Some(interval) => w.run_with_interval(interval).await?,
                None => w.run().await?,
            };
            // Initial render.
            match format {
                Format::Human => render::human(&rx.borrow_and_update()),
                Format::Json => println!("{}", serde_json::to_string(&*rx.borrow_and_update())?),
            }
            loop {
                tokio::select! {
                    result = rx.changed() => if result.is_err() { break; },
                    _ = tokio::signal::ctrl_c() => break,
                }
                match format {
                    Format::Human => render::human(&rx.borrow()),
                    Format::Json => println!("{}", serde_json::to_string(&*rx.borrow())?),
                }
            }
            handle.abort();
        }
        Command::Explain { mac } => {
            let w = Watcher::new(mac).await?;
            let snap = w.snapshot().await;
            render::explain(&snap);
        }
        Command::List => {
            #[cfg(target_os = "linux")]
            list_linux().await?;
            #[cfg(target_os = "macos")]
            for device in sonyctl_core::list_devices().await? {
                println!(
                    "{}\t{}\t{}\t{}",
                    device.address.as_deref().unwrap_or("?"),
                    if device.connected == Some(true) {
                        "connected"
                    } else {
                        "off"
                    },
                    device.label(),
                    device.object_path
                );
            }
        }
        Command::Connect { mac } => {
            let w = Watcher::new(mac).await?;
            w.connect_device().await?;
            println!("Connect requested.");
        }
        Command::Disconnect { mac } => {
            let w = Watcher::new(mac).await?;
            w.disconnect_device().await?;
            println!("Disconnect requested.");
        }
        Command::SetProfile { mac, profile } => {
            let w = Watcher::new(mac).await?;
            w.set_profile(&profile).await?;
            println!("Profile set to {profile}.");
        }
        Command::Anc(args) => sound::anc(args)?,
        Command::Eq(args) => sound::eq(args)?,
        Command::Dsee(args) => sound::dsee(args)?,
        Command::Sidetone(args) => sound::sidetone(args)?,
        Command::Devices(args) => sound::devices(args)?,
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn string_prop(
    map: &std::collections::HashMap<String, zvariant::OwnedValue>,
    key: &str,
) -> Option<String> {
    map.get(key).and_then(|v| String::try_from(v.clone()).ok())
}
#[cfg(target_os = "linux")]
fn bool_prop(
    map: &std::collections::HashMap<String, zvariant::OwnedValue>,
    key: &str,
) -> Option<bool> {
    map.get(key).and_then(|v| bool::try_from(v.clone()).ok())
}

#[cfg(target_os = "linux")]
async fn list_linux() -> Result<()> {
    let bz = sonyctl_core::bluez::BluezClient::new().await?;
    let objects = bz.managed_objects().await?;
    for (path, ifaces) in objects {
        let Some(dev) = ifaces.get("org.bluez.Device1") else {
            continue;
        };
        let icon = string_prop(dev, "Icon").unwrap_or_default();
        if !matches!(
            icon.as_str(),
            "audio-headset" | "audio-headphones" | "audio-card"
        ) {
            continue;
        }
        let addr = string_prop(dev, "Address").unwrap_or_default();
        let name = string_prop(dev, "Name").unwrap_or_else(|| "?".into());
        let connected = bool_prop(dev, "Connected").unwrap_or(false);
        println!(
            "{}\t{}\t{}\t{}",
            addr,
            if connected { "connected" } else { "off" },
            name,
            path,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_intervals_accept_units_and_fractions() {
        assert_eq!(parse_duration("250ms").unwrap(), Duration::from_millis(250));
        assert_eq!(parse_duration("1.5m").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_duration("2").unwrap(), Duration::from_secs(2));
    }

    #[test]
    fn polling_intervals_reject_zero_invalid_and_overflow() {
        for value in [
            "0",
            "0ms",
            "-1s",
            "NaN",
            "inf",
            "1e999s",
            "1d",
            "",
            "0.0000000001ms",
        ] {
            assert!(parse_duration(value).is_err(), "accepted {value}");
        }
    }
}
