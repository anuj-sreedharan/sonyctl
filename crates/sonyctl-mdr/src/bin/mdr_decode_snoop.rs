//! Decode MDR frames out of an Android btsnoop_hci.log capture.
//!
//! Walks the BTSnoop file (datalink type 1002 — HCI H4), reassembles ACL
//! fragments into L2CAP PDUs per connection handle, then scans the L2CAP
//! payload bytes for MDR frames (`0x3e ... 0x3c` with valid checksum).
//! `Frame::decode`'s checksum check makes false positives essentially
//! impossible — we don't need to parse RFCOMM, we just look for valid MDR
//! frames sitting in the byte stream.

use anyhow::{anyhow, Result};
use clap::Parser;
use sonyctl_mdr::frame::Frame;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;

#[derive(Parser)]
struct Args {
    /// Path to btsnoop_hci.log
    #[arg(short, long)]
    file: PathBuf,
    /// Filter to a specific data_type (hex, e.g. 0x0c)
    #[arg(long, value_parser = parse_hex_u8)]
    data_type: Option<u8>,
}

fn parse_hex_u8(s: &str) -> std::result::Result<u8, String> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    u8::from_str_radix(s, 16).map_err(|e| e.to_string())
}

const BTSNOOP_MAGIC: &[u8] = b"btsnoop\0";

fn main() -> Result<()> {
    let args = Args::parse();
    let mut reader = BufReader::new(File::open(&args.file)?);

    let mut header = [0u8; 16];
    reader.read_exact(&mut header)?;
    if &header[..8] != BTSNOOP_MAGIC {
        return Err(anyhow!("not a btsnoop file (bad magic)"));
    }
    let datalink = u32::from_be_bytes(header[12..16].try_into().unwrap());
    if datalink != 1002 {
        return Err(anyhow!("datalink {datalink} unsupported (expected 1002)"));
    }

    let mut reasm: HashMap<u16, Vec<u8>> = HashMap::new();
    let mut t0: Option<u64> = None;
    let mut count = 0usize;

    loop {
        let mut hdr = [0u8; 24];
        match reader.read_exact(&mut hdr) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let included_len = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
        let flags = u32::from_be_bytes(hdr[8..12].try_into().unwrap());
        let ts_us = u64::from_be_bytes(hdr[16..24].try_into().unwrap());
        let mut packet = vec![0u8; included_len];
        reader.read_exact(&mut packet)?;

        if packet.len() < 5 || packet[0] != 0x02 {
            continue; // only ACL data packets
        }
        let acl = &packet[1..];
        let handle_field = u16::from_le_bytes([acl[0], acl[1]]);
        let handle = handle_field & 0x0fff;
        let pb = (handle_field >> 12) & 0x3;
        let data_len = u16::from_le_bytes([acl[2], acl[3]]) as usize;
        if acl.len() < 4 + data_len {
            continue;
        }
        let data = &acl[4..4 + data_len];

        // bit 0 of flags: 0 = host sent (TX, phone→headset), 1 = host received (RX, headset→phone)
        let direction_rx = (flags & 0x1) != 0;

        match pb {
            0b10 | 0b00 | 0b11 => {
                reasm.insert(handle, data.to_vec());
            }
            0b01 => {
                if let Some(buf) = reasm.get_mut(&handle) {
                    buf.extend_from_slice(data);
                } else {
                    continue;
                }
            }
            _ => unreachable!(),
        }

        let buf = match reasm.get(&handle) {
            Some(b) if b.len() >= 4 => b,
            _ => continue,
        };
        let l2cap_len = u16::from_le_bytes([buf[0], buf[1]]) as usize;
        let cid = u16::from_le_bytes([buf[2], buf[3]]);
        if buf.len() < 4 + l2cap_len {
            continue;
        }
        let pdu = reasm.remove(&handle).unwrap();
        let l2cap_payload = &pdu[4..4 + l2cap_len];

        // Scan for MDR frames inside the L2CAP payload.
        let mut i = 0;
        while i < l2cap_payload.len() {
            if l2cap_payload[i] == 0x3e {
                if let Ok((frame, consumed)) = Frame::decode(&l2cap_payload[i..]) {
                    if let Some(want) = args.data_type {
                        if frame.data_type != want {
                            i += consumed;
                            continue;
                        }
                    }
                    if t0.is_none() {
                        t0 = Some(ts_us);
                    }
                    let rel_ms = (ts_us - t0.unwrap()) as f64 / 1000.0;
                    let dir = if direction_rx { "RX" } else { "TX" };
                    println!(
                        "[{:>10.1}ms] {} hdl={:#06x} cid={:#06x} type={:#04x} seq={:#04x} len={:>3} payload={}",
                        rel_ms,
                        dir,
                        handle,
                        cid,
                        frame.data_type,
                        frame.seq,
                        frame.payload.len(),
                        hex::encode(&frame.payload)
                    );
                    count += 1;
                    i += consumed;
                    continue;
                }
            }
            i += 1;
        }
    }

    eprintln!("decoded {count} MDR frames");
    Ok(())
}
