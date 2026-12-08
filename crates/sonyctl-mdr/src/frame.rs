//! MDR frame codec.
//!
//! Wire format (per the ohm-app reverse-engineering project, Sony XM-series
//! headphones, observed identically on XM3/XM4/XM5):
//!
//! ```text
//!   ┌──────┬──────────┬─────────┬──────────────┬───────────┬────────────┬──────┐
//!   │ 0x3E │ data_type│ seq_num │ length [u32] │ payload…  │ checksum   │ 0x3C │
//!   │  SOF │  1 byte  │ 1 byte  │ big-endian   │ ≥ 0 bytes │ 1 byte     │ EOF  │
//!   └──────┴──────────┴─────────┴──────────────┴───────────┴────────────┴──────┘
//! ```
//!
//! - `data_type`: 0x00 = ACK, 0x01 = NORMAL request/response, 0x09 = NCASM
//!   (noise-cancelling / ambient sound), 0x0c = NCASM_NTFY, etc. Full table
//!   in the ohm-app docs.
//! - `seq_num`: alternates 0/1 across requests; an ACK carries the sequence
//!   number expected next (`seq ^ 1`).
//! - `length`: payload length, big-endian u32.
//! - `checksum`: byte-sum of (`data_type`, `seq_num`, length bytes, payload),
//!   mod 256.
//! - In transit, every byte in the *checksum-covered region* that equals
//!   0x3C, 0x3D, or 0x3E is escaped: byte → `0x3D, byte ^ 0x10`. The
//!   checksum byte itself is also escaped if it falls in that range; the
//!   SOF/EOF bytes are not part of escaping.
//!
//! INIT handshake:
//!   - Client → headphones: `data_type=0x00`, `payload=[0x00, 0x00]`
//!     (well-known "INIT_REQUEST"). Sequence 0 on first.
//!   - Headphones → client: ACK with `data_type=0x01`, then a NORMAL frame
//!     with `payload=[0x01, ...]` (INIT_REPLY).
//!
//! This module is data-only — RFCOMM is in `crate::rfcomm`.

use thiserror::Error;

pub const SOF: u8 = 0x3e;
pub const EOF: u8 = 0x3c;
pub const ESC: u8 = 0x3d;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub data_type: u8,
    pub seq: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("frame too short ({0} bytes)")]
    Short(usize),
    #[error("missing SOF (got {0:#04x})")]
    MissingSof(u8),
    #[error("missing EOF (got {0:#04x})")]
    MissingEof(u8),
    #[error("declared length {declared} but payload has {actual}")]
    LengthMismatch { declared: u32, actual: usize },
    #[error("checksum mismatch: declared {declared:#04x}, computed {computed:#04x}")]
    Checksum { declared: u8, computed: u8 },
    #[error("dangling escape at end of frame")]
    DanglingEscape,
}

impl Frame {
    /// Build a NORMAL request, the "Hello, are you there?" frame.
    pub fn init_request(seq: u8) -> Self {
        Self {
            data_type: 0x00,
            seq,
            payload: vec![0x00, 0x00],
        }
    }

    /// Acknowledge `received`. The ACK carries the *next* expected sequence
    /// number; echoing the received one makes the headset re-send forever.
    pub fn ack(received: &Self) -> Self {
        Self {
            data_type: 0x01,
            seq: received.seq ^ 1,
            payload: vec![],
        }
    }

    /// Sum-mod-256 checksum over (data_type, seq, length-bytes, payload).
    /// SOF/EOF and the checksum byte itself are excluded.
    fn compute_checksum(&self) -> u8 {
        let len = self.payload.len() as u32;
        let mut sum: u32 = self.data_type as u32 + self.seq as u32;
        sum += ((len >> 24) & 0xff) + ((len >> 16) & 0xff) + ((len >> 8) & 0xff) + (len & 0xff);
        for b in &self.payload {
            sum = sum.wrapping_add(*b as u32);
        }
        (sum & 0xff) as u8
    }

    /// Encode to a transmittable byte stream (with SOF/EOF and escaping).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.payload.len() + 8);
        out.push(SOF);

        let len = self.payload.len() as u32;
        let header_and_payload = {
            let mut v = Vec::with_capacity(self.payload.len() + 6);
            v.push(self.data_type);
            v.push(self.seq);
            v.extend_from_slice(&len.to_be_bytes());
            v.extend_from_slice(&self.payload);
            v
        };
        let checksum = self.compute_checksum();

        for &b in &header_and_payload {
            push_escaped(&mut out, b);
        }
        push_escaped(&mut out, checksum);

        out.push(EOF);
        out
    }

    /// Decode a single complete frame from `bytes`. Returns the frame and
    /// the number of bytes consumed (so the caller can keep parsing more
    /// frames out of a buffer).
    pub fn decode(bytes: &[u8]) -> Result<(Self, usize), FrameError> {
        if bytes.len() < 8 {
            return Err(FrameError::Short(bytes.len()));
        }
        if bytes[0] != SOF {
            return Err(FrameError::MissingSof(bytes[0]));
        }

        // Find the next EOF (skipping bytes preceded by ESC).
        let mut i = 1;
        let eof_idx = loop {
            if i >= bytes.len() {
                return Err(FrameError::Short(bytes.len()));
            }
            if bytes[i] == ESC {
                i += 2;
                continue;
            }
            if bytes[i] == EOF {
                break i;
            }
            i += 1;
        };

        let mut unescaped = Vec::with_capacity(eof_idx - 1);
        let mut k = 1;
        while k < eof_idx {
            if bytes[k] == ESC {
                if k + 1 >= eof_idx {
                    return Err(FrameError::DanglingEscape);
                }
                unescaped.push(bytes[k + 1] ^ 0x10);
                k += 2;
            } else {
                unescaped.push(bytes[k]);
                k += 1;
            }
        }

        if unescaped.len() < 7 {
            return Err(FrameError::Short(unescaped.len()));
        }
        let data_type = unescaped[0];
        let seq = unescaped[1];
        let declared_len = u32::from_be_bytes([
            unescaped[2],
            unescaped[3],
            unescaped[4],
            unescaped[5],
        ]);
        let body_end = 6 + declared_len as usize;
        if body_end + 1 != unescaped.len() {
            return Err(FrameError::LengthMismatch {
                declared: declared_len,
                actual: unescaped.len().saturating_sub(7),
            });
        }
        let payload = unescaped[6..body_end].to_vec();
        let declared_checksum = unescaped[body_end];

        let frame = Self {
            data_type,
            seq,
            payload,
        };
        let computed = frame.compute_checksum();
        if computed != declared_checksum {
            return Err(FrameError::Checksum {
                declared: declared_checksum,
                computed,
            });
        }
        Ok((frame, eof_idx + 1))
    }
}

fn push_escaped(out: &mut Vec<u8>, b: u8) {
    if b == SOF || b == EOF || b == ESC {
        out.push(ESC);
        out.push(b ^ 0x10);
    } else {
        out.push(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_init_request() {
        let f = Frame::init_request(0);
        let bytes = f.encode();
        let (decoded, consumed) = Frame::decode(&bytes).unwrap();
        assert_eq!(decoded, f);
        assert_eq!(consumed, bytes.len());
    }

    #[test]
    fn ack_flips_the_sequence_number() {
        // Captured from a WH-1000XM6 acknowledging INIT seq=0.
        let ack = Frame::ack(&Frame::init_request(0));
        assert_eq!(ack.encode(), [0x3e, 1, 1, 0, 0, 0, 0, 2, 0x3c]);
    }

    #[test]
    fn checksum_for_known_init() {
        // INIT_REQUEST seq=0 payload=[0x00, 0x00] (8-byte length 0x00000002):
        //   data_type 0x00 + seq 0x00 + len bytes 0x00 0x00 0x00 0x02
        //   + payload 0x00 0x00 = 0x02. Easy enough.
        let f = Frame::init_request(0);
        assert_eq!(f.compute_checksum(), 0x02);
    }

    #[test]
    fn escapes_payload_bytes() {
        let f = Frame {
            data_type: 0x09,
            seq: 1,
            payload: vec![SOF, 0xaa, EOF, ESC],
        };
        let bytes = f.encode();
        // Verify each escaped byte is preceded by ESC and XOR-shifted.
        // SOF(0x3e) appears in the payload at position 6 (after the 6-byte
        // header) → should be encoded as ESC 0x2e.
        let payload_start = 1 // SOF
            + 1 // data_type
            + 1 // seq
            + 4 // len
            ;
        assert_eq!(bytes[payload_start], ESC);
        assert_eq!(bytes[payload_start + 1], SOF ^ 0x10);
        let (decoded, _) = Frame::decode(&bytes).unwrap();
        assert_eq!(decoded, f);
    }

    #[test]
    fn rejects_bad_checksum() {
        let f = Frame::init_request(0);
        let mut bytes = f.encode();
        // Find the checksum byte: it's just before EOF, possibly preceded
        // by ESC. For init_request, checksum is 0x02 → not escaped, so
        // bytes[len - 2] is the checksum.
        let cks_pos = bytes.len() - 2;
        bytes[cks_pos] ^= 0xff;
        assert!(matches!(Frame::decode(&bytes), Err(FrameError::Checksum { .. })));
    }
}
