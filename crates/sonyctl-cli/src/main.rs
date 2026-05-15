use std::time::Duration;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use sonyctl_core::Watcher;

mod render;

#[derive(Parser, Debug)]
#[command(name = "sonyctl", version, about = "Bluetooth headset monitor & controller")]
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
    let n: f64 = num.parse().map_err(|e: std::num::ParseFloatError| e.to_string())?;
    let dur = match unit {
        "ms" => Duration::from_millis(n as u64),
        "" | "s" => Duration::from_secs_f64(n),
        "m" => Duration::from_secs_f64(n * 60.0),
        "h" => Duration::from_secs_f64(n * 3600.0),
        other => return Err(format!("unknown unit: {other}")),
    };
    Ok(dur)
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
    /// List BlueZ audio devices.
    List,
    /// Connect via BlueZ.
    Connect {
        #[arg(long)]
        mac: String,
    },
    /// Disconnect via BlueZ.
    Disconnect {
        #[arg(long)]
        mac: String,
    },
    /// Switch the bluez_card profile (e.g. `headset-head-unit-msbc`).
    SetProfile {
        #[arg(long)]
        mac: String,
        profile: String,
    },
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
        Command::Watch { mac, format, interval: _ } => {
            let w = Watcher::new(mac).await?;
            let (mut rx, _handle) = w.run().await?;
            // Initial render.
            match format {
                Format::Human => render::human(&rx.borrow_and_update()),
                Format::Json => println!("{}", serde_json::to_string(&*rx.borrow_and_update())?),
            }
            while rx.changed().await.is_ok() {
                match format {
                    Format::Human => render::human(&rx.borrow()),
                    Format::Json => println!("{}", serde_json::to_string(&*rx.borrow())?),
                }
            }
        }
        Command::Explain { mac } => {
            let w = Watcher::new(mac).await?;
            let snap = w.snapshot().await;
            render::explain(&snap);
        }
        Command::List => {
            let bz = sonyctl_core::bluez::BluezClient::new().await?;
            let objects = bz.managed_objects().await?;
            for (path, ifaces) in objects {
                let Some(dev) = ifaces.get("org.bluez.Device1") else { continue };
                let icon = string_prop(dev, "Icon").unwrap_or_default();
                if !matches!(icon.as_str(), "audio-headset" | "audio-headphones" | "audio-card") {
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
    }
    Ok(())
}

fn string_prop(map: &std::collections::HashMap<String, zvariant::OwnedValue>, key: &str) -> Option<String> {
    map.get(key).and_then(|v| String::try_from(v.clone()).ok())
}
fn bool_prop(map: &std::collections::HashMap<String, zvariant::OwnedValue>, key: &str) -> Option<bool> {
    map.get(key).and_then(|v| bool::try_from(v.clone()).ok())
}
