//! `mdr-handshake` — open the MDR control channel, send the well-known
//! INIT_REQUEST, then passively read every frame the headset sends back
//! for `--duration`. Decodes each frame so we can map opcodes to device
//! features without referring to a third-party app.
//!
//! This is a *read-leaning* tool. The only frame we transmit is
//! INIT_REQUEST (and an ACK for any unsolicited frame the headset sends,
//! so the headset doesn't time out the session). We do not send any
//! command we don't understand.

use std::io::Write;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use sonyctl_mdr::frame::{Frame, FrameError, EOF, SOF};
use sonyctl_mdr::rfcomm::RfcommStream;

#[derive(Parser, Debug)]
#[command(name = "mdr-handshake", about = "Send INIT_REQUEST + capture follow-up MDR frames")]
struct Cli {
    /// Headphone MAC.
    #[arg(long)]
    mac: String,
    /// RFCOMM channel (default: 9, the WH-1000XM6 MDR channel).
    #[arg(long, default_value_t = 9)]
    channel: u8,
    /// How long to keep listening after the INIT exchange.
    #[arg(long, default_value_t = 3000)]
    listen_ms: u64,
    /// Acknowledge every frame the headset sends with our own ACK.
    #[arg(long, default_value_t = true)]
    ack: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let listen_total = Duration::from_millis(cli.listen_ms);

    println!(
        "Connecting to {} on RFCOMM channel {} …",
        cli.mac, cli.channel
    );
    let mut s = RfcommStream::connect(&cli.mac, cli.channel, Duration::from_millis(800))
        .context("RFCOMM connect")?;

    let init = Frame::init_request(0);
    let bytes = init.encode();
    println!("→ INIT_REQUEST  ({})", hex::encode(&bytes));
    s.write_all(&bytes).context("write INIT_REQUEST")?;

    // Buffer for partial frames split across reads.
    let mut accum: Vec<u8> = Vec::with_capacity(2048);
    let mut buf = [0u8; 256];
    let started = Instant::now();
    let mut frames = 0;

    while started.elapsed() < listen_total {
        let n = s.read(&mut buf).context("read")?;
        if n == 0 {
            // Brief idle — keep listening until total deadline.
            continue;
        }
        accum.extend_from_slice(&buf[..n]);
        // Drain every complete frame from `accum`.
        loop {
            // Skip leading garbage to first SOF.
            if let Some(pos) = accum.iter().position(|&b| b == SOF) {
                if pos > 0 {
                    let _drained = accum.drain(..pos).collect::<Vec<_>>();
                }
            } else {
                accum.clear();
                break;
            }
            // Need at least a closed frame (SOF…EOF).
            let Some(eof_off) = accum
                .iter()
                .skip(1)
                .position(|&b| b == EOF)
                .map(|i| i + 1)
            else {
                break;
            };
            let raw = accum[..=eof_off].to_vec();
            match Frame::decode(&raw) {
                Ok((f, used)) => {
                    print_frame(&f, &raw);
                    frames += 1;
                    if cli.ack {
                        // Send our ACK with the headset's seq echoed back.
                        // The MDR ACK is data_type=0x01, payload=[].
                        let ack = Frame {
                            data_type: 0x01,
                            seq: f.seq,
                            payload: vec![],
                        };
                        let abytes = ack.encode();
                        let _ = s.write_all(&abytes);
                    }
                    accum.drain(..used);
                }
                Err(FrameError::Short(_)) => break,
                Err(e) => {
                    eprintln!("← frame decode error: {e:?} (raw {})", hex::encode(&raw));
                    accum.drain(..=eof_off);
                }
            }
            if accum.is_empty() {
                break;
            }
        }
        // Small idle to give the OS a chance to fill more bytes.
        std::thread::sleep(Duration::from_millis(50));
    }

    println!();
    println!("Captured {} frame(s) in {:.1}s.", frames, listen_total.as_secs_f64());
    if !accum.is_empty() {
        println!("Trailing bytes (no EOF yet): {}", hex::encode(&accum));
    }
    Ok(())
}

fn print_frame(f: &Frame, raw: &[u8]) {
    let kind = describe_data_type(f.data_type);
    println!(
        "← data_type={:#04x} ({}) seq={} payload[{}]={}",
        f.data_type,
        kind,
        f.seq,
        f.payload.len(),
        hex::encode(&f.payload),
    );
    let _ = std::io::stdout().flush();
    let _ = raw; // raw available for verbose mode if needed.
}

/// Best-effort labels per the ohm-app reverse-engineering docs. Anything
/// we haven't seen yet is reported as `?`.
fn describe_data_type(t: u8) -> &'static str {
    match t {
        0x00 => "NORMAL/INIT-family",
        0x01 => "ACK",
        0x09 => "NCASM_PARAM (legacy)",
        0x0c => "COMMAND_1",
        0x0d => "COMMAND_1_NTFY",
        0x0e => "COMMAND_2",
        0x0f => "COMMAND_2_NTFY",
        _ => "?",
    }
}
