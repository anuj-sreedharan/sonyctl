//! `mdr-send` — open MDR channel, optionally send INIT_REQUEST, then send
//! one user-supplied frame and listen for replies.
//!
//! Usage:
//!     mdr-send --mac AA:BB:CC:DD:EE:FF \
//!              --data-type 0x0c \
//!              --payload 102000     # hex bytes of frame payload
//!
//! Safety: this is a research tool. It will write whatever bytes you give
//! it to the headset. Do not run with random payloads — only with command
//! bytes you have positively identified as read-only GETs from a public
//! source. SET commands without understanding the parameter format can
//! leave the headset in unexpected states (worst case: factory reset).

use std::io::Write;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use clap::Parser;
use sonyctl_mdr::frame::{Frame, FrameError, EOF, SOF};
use sonyctl_mdr::rfcomm::RfcommStream;

#[derive(Parser, Debug)]
#[command(name = "mdr-send", about = "Send one MDR frame and listen for replies")]
struct Cli {
    /// Headphone MAC.
    #[arg(long)]
    mac: String,
    /// RFCOMM channel.
    #[arg(long, default_value_t = 9)]
    channel: u8,
    /// Frame data_type byte (e.g. 0x0c for DATA_MDR / COMMAND_1).
    #[arg(long, value_parser = parse_byte)]
    data_type: u8,
    /// Frame sequence number (0 or 1; alternates on the wire).
    #[arg(long, default_value_t = 0, value_parser = parse_byte)]
    seq: u8,
    /// Frame payload as a hex string (e.g. `102000` for [0x10, 0x20, 0x00]).
    #[arg(long, default_value = "")]
    payload: String,
    /// Skip the INIT_REQUEST exchange that normally precedes commands.
    #[arg(long)]
    no_init: bool,
    /// How long to listen after the send.
    #[arg(long, default_value_t = 2500)]
    listen_ms: u64,
}

fn parse_byte(s: &str) -> Result<u8, String> {
    let s = s.trim().trim_start_matches("0x");
    u8::from_str_radix(s, 16).map_err(|e| e.to_string())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let payload =
        hex::decode(&cli.payload).map_err(|e| anyhow!("payload must be hex: {e}"))?;

    println!(
        "Connecting to {} on RFCOMM channel {} …",
        cli.mac, cli.channel
    );
    let mut s = RfcommStream::connect(&cli.mac, cli.channel, Duration::from_millis(800))
        .context("RFCOMM connect")?;

    if !cli.no_init {
        let init = Frame::init_request(0);
        let bytes = init.encode();
        println!("→ INIT  ({})", hex::encode(&bytes));
        s.write_all(&bytes).context("write INIT")?;
        // Drain the ACK before sending the real command so we don't
        // confuse interleaved replies.
        let _ = drain_for(&mut s, Duration::from_millis(500));
    }

    let f = Frame {
        data_type: cli.data_type,
        seq: cli.seq,
        payload,
    };
    let bytes = f.encode();
    println!(
        "→ data_type={:#04x} seq={} payload[{}]={}  wire={}",
        f.data_type,
        f.seq,
        f.payload.len(),
        hex::encode(&f.payload),
        hex::encode(&bytes),
    );
    s.write_all(&bytes).context("write command")?;

    drain_for(&mut s, Duration::from_millis(cli.listen_ms))?;
    Ok(())
}

/// Read frames from the socket for `dur` and pretty-print each one.
fn drain_for(s: &mut RfcommStream, dur: Duration) -> Result<()> {
    let mut accum: Vec<u8> = Vec::with_capacity(4096);
    let mut buf = [0u8; 256];
    let started = Instant::now();
    while started.elapsed() < dur {
        let n = s.read(&mut buf).context("read")?;
        if n == 0 {
            continue;
        }
        accum.extend_from_slice(&buf[..n]);
        loop {
            if let Some(pos) = accum.iter().position(|&b| b == SOF) {
                if pos > 0 {
                    accum.drain(..pos);
                }
            } else {
                accum.clear();
                break;
            }
            let Some(eof_off) = accum.iter().skip(1).position(|&b| b == EOF).map(|i| i + 1) else {
                break;
            };
            let raw = accum[..=eof_off].to_vec();
            match Frame::decode(&raw) {
                Ok((f, used)) => {
                    println!(
                        "← data_type={:#04x} ({}) seq={} payload[{}]={}",
                        f.data_type,
                        describe(f.data_type),
                        f.seq,
                        f.payload.len(),
                        hex::encode(&f.payload),
                    );
                    let _ = std::io::stdout().flush();
                    if f.data_type != 0x01 {
                        s.write_all(&Frame::ack(&f).encode()).context("write ACK")?;
                    }
                    accum.drain(..used);
                }
                Err(FrameError::Short(_)) => break,
                Err(e) => {
                    eprintln!("← decode error: {e:?} raw={}", hex::encode(&raw));
                    accum.drain(..=eof_off);
                }
            }
            if accum.is_empty() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    if !accum.is_empty() {
        println!("trailing buffer: {}", hex::encode(&accum));
    }
    Ok(())
}

fn describe(t: u8) -> &'static str {
    match t {
        0x00 => "DATA / INIT-family",
        0x01 => "ACK",
        0x09 => "NCASM_PARAM (legacy)",
        0x0c => "DATA_MDR / COMMAND_1",
        0x0d => "DATA_COMMON",
        0x0e => "DATA_MDR_NO2 / COMMAND_2",
        _ => "?",
    }
}
