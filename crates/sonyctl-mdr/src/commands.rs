//! Typed MDR commands for the Sony WH-1000XM6.
//!
//! `Session` holds the RFCOMM channel open and tracks the outgoing seq
//! counter. After `Session::open` performs the INIT handshake, subsequent
//! commands toggle seq starting at 1 (per `MDR_PROBE_RESULTS.md` §1).
//!
//! Currently exposed: `get_ncasm` / `set_ncasm` (ANC + Ambient Sound +
//! voice passthrough + ambient level + auto ambient). Decoded from an
//! Android btsnoop capture of the official Sony Sound Connect app on
//! 2026-05-02 — see `docs/MDR_PROBE_RESULTS.md` §6.

use std::io;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::frame::{Frame, FrameError, EOF, SOF};
use crate::rfcomm::RfcommStream;

const DT_DATA_MDR: u8 = 0x0c;
const DT_ACK: u8 = 0x01;

const NCASM_SUB: u8 = 0x19;
const OP_NCASM_GET: u8 = 0x66;
const OP_NCASM_GET_REPLY: u8 = 0x67;
const OP_NCASM_SET: u8 = 0x68;
const OP_NCASM_NOTIFY: u8 = 0x69;

/// User-facing ANC mode. `NcasmState::mode` collapses the on-wire
/// "feature enabled" + "ambient vs NC" pair into this single value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AncMode {
    Off,
    NoiseCancelling,
    AmbientSound,
}

/// Full snapshot of the ANC/Ambient subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcasmState {
    pub mode: AncMode,
    /// Voice Passthrough / Focus on Voice. Only meaningful when
    /// `mode == AmbientSound`, but the device tracks it independently.
    pub voice_passthrough: bool,
    /// Ambient sound level, 1..=20. The device clamps and round-trips
    /// values outside the range; we accept the clamp.
    pub ambient_level: u8,
    /// Auto Ambient Sound (adaptive control).
    pub auto_ambient: bool,
}

impl Default for NcasmState {
    fn default() -> Self {
        Self {
            mode: AncMode::Off,
            voice_passthrough: false,
            ambient_level: 20,
            auto_ambient: false,
        }
    }
}

impl NcasmState {
    /// Encode to the 9-byte SET payload `[0x68, 0x19, 1, B, M, V, L, A, 0]`.
    /// `persist=1` is the "commit/persist" flag that matches what the
    /// official app sends on slider release.
    pub fn encode_set(&self) -> [u8; 9] {
        let (enabled, mode_ambient) = match self.mode {
            AncMode::Off => (0, 0),
            AncMode::NoiseCancelling => (1, 0),
            AncMode::AmbientSound => (1, 1),
        };
        [
            OP_NCASM_SET,
            NCASM_SUB,
            1, // persist
            enabled,
            mode_ambient,
            self.voice_passthrough as u8,
            self.ambient_level.clamp(1, 20),
            self.auto_ambient as u8,
            0,
        ]
    }

    /// Decode from a 9-byte payload of any of the NCASM opcodes (0x67/0x68/0x69).
    /// `body` must include the leading `[opcode, sub, …]` bytes.
    pub fn decode(body: &[u8]) -> Result<Self, NcasmError> {
        if body.len() < 9 {
            return Err(NcasmError::ShortPayload(body.len()));
        }
        if body[1] != NCASM_SUB {
            return Err(NcasmError::UnexpectedSub(body[1]));
        }
        let enabled = body[3] != 0;
        let ambient = body[4] != 0;
        let mode = match (enabled, ambient) {
            (false, _) => AncMode::Off,
            (true, false) => AncMode::NoiseCancelling,
            (true, true) => AncMode::AmbientSound,
        };
        Ok(Self {
            mode,
            voice_passthrough: body[5] != 0,
            ambient_level: body[6],
            auto_ambient: body[7] != 0,
        })
    }
}

#[derive(Debug, Error)]
pub enum NcasmError {
    #[error("payload too short: {0} bytes")]
    ShortPayload(usize),
    #[error("unexpected NCASM sub-opcode: {0:#04x}")]
    UnexpectedSub(u8),
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("frame: {0}")]
    Frame(#[from] FrameError),
    #[error("ncasm: {0}")]
    Ncasm(#[from] NcasmError),
    #[error("timeout waiting for {what}")]
    Timeout { what: &'static str },
}

/// A long-lived MDR control session. The seq counter alternates 0/1 across
/// commands; after the INIT handshake (server ACKed seq=1) the first user
/// command goes with seq=1, the next with seq=0, etc.
pub struct Session {
    stream: RfcommStream,
    accum: Vec<u8>,
    /// Seq to use for the *next* outgoing command.
    next_seq: u8,
}

impl Session {
    /// Open a new MDR session: connect on RFCOMM channel `channel`, send
    /// INIT_REQUEST, drain the ACK + INIT_REPLY. After this returns, the
    /// session is ready for commands.
    pub fn open(mac: &str, channel: u8) -> Result<Self, SessionError> {
        let stream = RfcommStream::connect(mac, channel, Duration::from_millis(800))?;
        let mut s = Self {
            stream,
            accum: Vec::with_capacity(2048),
            next_seq: 0,
        };

        // INIT: send seq=0 with payload [0x00, 0x00], expect ACK then a
        // NORMAL reply. The server's ACK will be seq=1, so our next
        // command must go with seq=1.
        let init = Frame::init_request(0);
        s.stream.write_all(&init.encode())?;
        // Drain whatever comes in for ~600ms — the official app waits
        // ~150ms but be defensive.
        let _ = s.read_until(Duration::from_millis(600), |_| false);
        s.next_seq = 1;
        Ok(s)
    }

    /// Send a request and wait for a frame matching `accept`. Returns the
    /// matching frame. ACK frames (data_type=0x01) and frames the predicate
    /// rejects are buffered/discarded but we keep reading until timeout.
    fn request(
        &mut self,
        payload: &[u8],
        accept: impl Fn(&Frame) -> bool,
        timeout: Duration,
        what: &'static str,
    ) -> Result<Frame, SessionError> {
        let seq = self.next_seq;
        self.next_seq ^= 1;
        let f = Frame {
            data_type: DT_DATA_MDR,
            seq,
            payload: payload.to_vec(),
        };
        self.stream.write_all(&f.encode())?;

        match self.read_until(timeout, accept)? {
            Some(f) => Ok(f),
            None => Err(SessionError::Timeout { what }),
        }
    }

    /// Read frames from the socket until either `accept` returns true or
    /// `total` elapses. Returns the matching frame, or None on timeout.
    /// All frames consumed in the meantime are dropped (we ACK device-
    /// initiated DATA_MDR frames on the way through to keep the session
    /// alive).
    fn read_until(
        &mut self,
        total: Duration,
        accept: impl Fn(&Frame) -> bool,
    ) -> Result<Option<Frame>, SessionError> {
        let started = Instant::now();
        let mut buf = [0u8; 256];
        while started.elapsed() < total {
            let n = self.stream.read(&mut buf)?;
            if n == 0 {
                continue;
            }
            self.accum.extend_from_slice(&buf[..n]);
            while let Some(frame) = self.try_pop_frame()? {
                // ACK device-initiated non-ACK frames so the headset
                // doesn't time out the session.
                if frame.data_type != DT_ACK {
                    let ack = Frame {
                        data_type: DT_ACK,
                        seq: frame.seq,
                        payload: vec![],
                    };
                    let _ = self.stream.write_all(&ack.encode());
                }
                if accept(&frame) {
                    return Ok(Some(frame));
                }
            }
        }
        Ok(None)
    }

    /// Try to pop one complete frame from the head of `accum`. Returns
    /// Ok(None) if more bytes are needed.
    fn try_pop_frame(&mut self) -> Result<Option<Frame>, SessionError> {
        // Skip leading garbage to first SOF.
        if let Some(pos) = self.accum.iter().position(|&b| b == SOF) {
            if pos > 0 {
                self.accum.drain(..pos);
            }
        } else {
            self.accum.clear();
            return Ok(None);
        }
        let Some(eof_off) = self
            .accum
            .iter()
            .skip(1)
            .position(|&b| b == EOF)
            .map(|i| i + 1)
        else {
            return Ok(None);
        };
        let raw_len = eof_off + 1;
        match Frame::decode(&self.accum[..raw_len]) {
            Ok((f, used)) => {
                self.accum.drain(..used);
                Ok(Some(f))
            }
            Err(FrameError::Short(_)) => Ok(None),
            Err(e) => {
                // Bad frame — skip past EOF and keep going.
                self.accum.drain(..raw_len);
                Err(e.into())
            }
        }
    }

    pub fn get_ncasm(&mut self) -> Result<NcasmState, SessionError> {
        let f = self.request(
            &[OP_NCASM_GET, NCASM_SUB],
            |f| {
                f.data_type == DT_DATA_MDR
                    && f.payload.first() == Some(&OP_NCASM_GET_REPLY)
                    && f.payload.get(1) == Some(&NCASM_SUB)
            },
            Duration::from_millis(1500),
            "NCASM GET reply",
        )?;
        Ok(NcasmState::decode(&f.payload)?)
    }

    pub fn set_ncasm(&mut self, state: NcasmState) -> Result<NcasmState, SessionError> {
        let payload = state.encode_set();
        let f = self.request(
            &payload,
            |f| {
                f.data_type == DT_DATA_MDR
                    && f.payload.first() == Some(&OP_NCASM_NOTIFY)
                    && f.payload.get(1) == Some(&NCASM_SUB)
            },
            Duration::from_millis(2000),
            "NCASM notify",
        )?;
        Ok(NcasmState::decode(&f.payload)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_off() {
        let s = NcasmState {
            mode: AncMode::Off,
            voice_passthrough: false,
            ambient_level: 20,
            auto_ambient: false,
        };
        // Snoop captured: 68 19 01 00 ?? ?? 14 00 00 (Off retains prior fields)
        let bytes = s.encode_set();
        assert_eq!(bytes[0], 0x68);
        assert_eq!(bytes[1], 0x19);
        assert_eq!(bytes[2], 0x01);
        assert_eq!(bytes[3], 0x00); // disabled
        assert_eq!(bytes[6], 20);
        assert_eq!(bytes[8], 0x00);
    }

    #[test]
    fn encode_noise_cancelling() {
        // From snoop: action 3 (Noise Cancelling) → 68 19 01 01 00 00 14 00 00
        let s = NcasmState {
            mode: AncMode::NoiseCancelling,
            voice_passthrough: false,
            ambient_level: 20,
            auto_ambient: false,
        };
        assert_eq!(
            s.encode_set(),
            [0x68, 0x19, 0x01, 0x01, 0x00, 0x00, 0x14, 0x00, 0x00]
        );
    }

    #[test]
    fn encode_ambient_with_voice_and_auto() {
        // Combine action 9 (voice on) + 7 (auto on): 68 19 01 01 01 01 14 01 00
        let s = NcasmState {
            mode: AncMode::AmbientSound,
            voice_passthrough: true,
            ambient_level: 20,
            auto_ambient: true,
        };
        assert_eq!(
            s.encode_set(),
            [0x68, 0x19, 0x01, 0x01, 0x01, 0x01, 0x14, 0x01, 0x00]
        );
    }

    #[test]
    fn encode_ambient_level_1() {
        // Snoop action 5 commit: 68 19 01 01 01 00 01 00 00
        let s = NcasmState {
            mode: AncMode::AmbientSound,
            voice_passthrough: false,
            ambient_level: 1,
            auto_ambient: false,
        };
        assert_eq!(
            s.encode_set(),
            [0x68, 0x19, 0x01, 0x01, 0x01, 0x00, 0x01, 0x00, 0x00]
        );
    }

    #[test]
    fn encode_clamps_ambient_level() {
        let s = NcasmState {
            mode: AncMode::AmbientSound,
            voice_passthrough: false,
            ambient_level: 99, // out of range
            auto_ambient: false,
        };
        assert_eq!(s.encode_set()[6], 20);

        let s = NcasmState {
            ambient_level: 0,
            ..s
        };
        assert_eq!(s.encode_set()[6], 1);
    }

    #[test]
    fn decode_get_reply() {
        // Snoop GET reply at 3936ms: 67 19 01 01 00 00 14 00 00 (NC mode, level 20)
        let bytes = [0x67, 0x19, 0x01, 0x01, 0x00, 0x00, 0x14, 0x00, 0x00];
        let s = NcasmState::decode(&bytes).unwrap();
        assert_eq!(s.mode, AncMode::NoiseCancelling);
        assert!(!s.voice_passthrough);
        assert_eq!(s.ambient_level, 20);
        assert!(!s.auto_ambient);
    }

    #[test]
    fn decode_notify_voice_on() {
        // Snoop notify: 69 19 01 01 01 01 14 00 00
        let bytes = [0x69, 0x19, 0x01, 0x01, 0x01, 0x01, 0x14, 0x00, 0x00];
        let s = NcasmState::decode(&bytes).unwrap();
        assert_eq!(s.mode, AncMode::AmbientSound);
        assert!(s.voice_passthrough);
        assert!(!s.auto_ambient);
    }

    #[test]
    fn decode_notify_auto_on() {
        // Snoop notify: 69 19 01 01 01 00 14 01 00
        let bytes = [0x69, 0x19, 0x01, 0x01, 0x01, 0x00, 0x14, 0x01, 0x00];
        let s = NcasmState::decode(&bytes).unwrap();
        assert_eq!(s.mode, AncMode::AmbientSound);
        assert!(!s.voice_passthrough);
        assert!(s.auto_ambient);
    }

    #[test]
    fn roundtrip_set_then_decode() {
        let original = NcasmState {
            mode: AncMode::AmbientSound,
            voice_passthrough: true,
            ambient_level: 7,
            auto_ambient: true,
        };
        let bytes = original.encode_set();
        let decoded = NcasmState::decode(&bytes).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn decode_rejects_short() {
        assert!(matches!(
            NcasmState::decode(&[0x67, 0x19]),
            Err(NcasmError::ShortPayload(_))
        ));
    }

    #[test]
    fn decode_rejects_wrong_sub() {
        assert!(matches!(
            NcasmState::decode(&[0x67, 0x02, 0, 0, 0, 0, 0, 0, 0]),
            Err(NcasmError::UnexpectedSub(0x02))
        ));
    }
}
