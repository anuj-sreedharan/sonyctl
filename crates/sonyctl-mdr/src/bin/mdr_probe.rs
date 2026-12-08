//! `mdr-probe` — connect to each candidate Sony RFCOMM channel, send a
//! well-known MDR `INIT_REQUEST`, and report which channel(s) respond.
//!
//! Usage:
//!     mdr-probe --mac AA:BB:CC:DD:EE:FF
//!     mdr-probe --mac AA:BB:CC:DD:EE:FF --channels 9,12,13,14,19,20,21,23,25,26,27
//!
//! The headset must be **paired and connected** before running this. RFCOMM
//! probes do not establish a BR/EDR ACL link by themselves.

use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use sonyctl_mdr::frame::Frame;
use sonyctl_mdr::rfcomm::RfcommStream;
use tracing::{info, warn};

#[derive(Parser, Debug)]
#[command(name = "mdr-probe", about = "Probe Sony RFCOMM channels for MDR responders")]
struct Cli {
    /// Headphone MAC.
    #[arg(long)]
    mac: String,
    /// Comma-separated channel list (default: every Sony RFCOMM channel
    /// observed in the WH-1000XM6 SDP).
    #[arg(long, default_value = "9,12,13,14,19,20,21,23,25,26,27")]
    channels: String,
    /// Per-channel read timeout in milliseconds.
    #[arg(long, default_value_t = 1500)]
    read_timeout_ms: u64,
    /// Show raw bytes for every response (not just the decoded frame).
    #[arg(long)]
    raw: bool,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sonyctl_mdr=debug".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    anyhow::ensure!(
        cfg!(any(target_os = "linux", target_os = "macos")),
        "MDR channel probing requires Linux or macOS"
    );
    let channels: Vec<u8> = cli
        .channels
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::trim)
        .map(|s| s.parse().context("channel parse"))
        .collect::<Result<_>>()?;

    let timeout = Duration::from_millis(cli.read_timeout_ms);

    println!("Probing {} on {} channels …", cli.mac, channels.len());
    println!();
    let mut hits: Vec<(u8, String)> = Vec::new();

    for ch in channels {
        let res = probe_one(&cli.mac, ch, timeout, cli.raw);
        match res {
            Ok(ProbeOutcome::ValidFrame(label)) => {
                println!("  ch {ch:>2}: ✓  {label}");
                hits.push((ch, label));
            }
            Ok(ProbeOutcome::Garbage(n)) => {
                println!("  ch {ch:>2}: ?  read {n} bytes, no valid frame (probably non-MDR)");
            }
            Ok(ProbeOutcome::Silent) => {
                println!("  ch {ch:>2}: ·  connect OK, no response within {timeout:?}");
            }
            Err(e) => {
                println!("  ch {ch:>2}: ✗  {e:#}");
            }
        }
    }

    println!();
    if hits.is_empty() {
        println!("No MDR responder found.");
        println!();
        println!("Possible causes:");
        println!("  - Headset is not currently CONNECTED in BlueZ. Run:");
        println!("      bluetoothctl connect {}", cli.mac);
        println!("  - WH-1000XM6 uses a different framing than XM3-XM5.");
        println!("    Capture the Sony Sound Connect app over Bluetooth HCI snoop");
        println!("    on Android and decode it. See docs/MDR_PROBE_NOTES.md.");
    } else {
        println!("Candidate MDR control channel(s):");
        for (ch, label) in hits {
            println!("  - ch {ch:>2} → {label}");
        }
    }
    Ok(())
}

#[derive(Debug)]
enum ProbeOutcome {
    /// Got back a frame that decoded correctly.
    ValidFrame(String),
    /// Got bytes back, but framing didn't decode.
    Garbage(usize),
    /// Connect succeeded but no bytes within timeout.
    Silent,
}

fn probe_one(mac: &str, channel: u8, read_timeout: Duration, raw: bool) -> Result<ProbeOutcome> {
    let mut s = RfcommStream::connect(mac, channel, read_timeout)
        .with_context(|| format!("connect ch {channel}"))?;

    let req = Frame::init_request(0);
    let bytes = req.encode();
    s.write_all(&bytes)
        .with_context(|| format!("write INIT_REQUEST on ch {channel}"))?;

    let mut buf = [0u8; 256];
    let n = s
        .read(&mut buf)
        .with_context(|| format!("read on ch {channel}"))?;

    if n == 0 {
        return Ok(ProbeOutcome::Silent);
    }
    let view = &buf[..n];
    if raw {
        info!(channel, "raw response = {}", hex::encode(view));
    }

    match Frame::decode(view) {
        Ok((frame, consumed)) => {
            let label = format!(
                "MDR frame: data_type={:#04x} seq={} payload[{}]={}",
                frame.data_type,
                frame.seq,
                frame.payload.len(),
                hex::encode(&frame.payload)
            );
            if consumed < n {
                warn!(channel, extra = n - consumed, "trailing bytes after frame");
            }
            Ok(ProbeOutcome::ValidFrame(label))
        }
        Err(_) => Ok(ProbeOutcome::Garbage(n)),
    }
}
