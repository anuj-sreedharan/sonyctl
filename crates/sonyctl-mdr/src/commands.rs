//! Typed MDR commands for the Sony WH-1000XM6.
//!
//! `Session` holds the RFCOMM channel open and tracks the outgoing seq
//! counter: each ACK from the headset carries the seq to use next.
//!
//! This module has `get_ncasm` / `set_ncasm` (ANC + Ambient Sound + voice
//! passthrough + ambient level + auto ambient); `crate::eq` adds the
//! equalizer. NCASM was decoded from an
//! Android btsnoop capture of the official Sony Sound Connect app on
//! 2026-05-02 — see `docs/MDR_PROBE_RESULTS.md` §6.

use std::io;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::frame::{Frame, EOF, SOF};
use crate::rfcomm::RfcommStream;

const DT_DATA_MDR: u8 = 0x0c;
const DT_DATA_MDR_NO2: u8 = 0x0e;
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
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("ncasm: {0}")]
    Ncasm(#[from] NcasmError),
    #[error(transparent)]
    Eq(#[from] crate::eq::EqError),
    #[error(transparent)]
    Multipoint(#[from] crate::multipoint::MultipointError),
    #[error(transparent)]
    Dsee(#[from] crate::dsee::DseeError),
    #[error(transparent)]
    Sidetone(#[from] crate::sidetone::SidetoneError),
    #[error("timeout waiting for {what}")]
    Timeout { what: &'static str },
}

/// RFCOMM channel of the MDR control service on the WH-1000XM6.
pub const MDR_RFCOMM_CHANNEL: u8 = 9;

/// A long-lived MDR control session. The link is stop-and-wait in both
/// directions: an ACK carries the sequence number expected next (`seq ^ 1`),
/// and an unacknowledged frame is re-sent, blocking everything queued after it.
pub struct Session {
    stream: RfcommStream,
    accum: Vec<u8>,
    /// Seq to use for the *next* outgoing command.
    next_seq: u8,
    /// Auto-ambient sensitivity (last NCASM byte) as last reported, so that
    /// writes preserve the value chosen in Sony's app.
    ncasm_sensitivity: Option<u8>,
    /// General-setting slot that holds sidetone, once found.
    pub(crate) sidetone_slot: Option<u8>,
}

impl Session {
    /// Open a new MDR session: connect on RFCOMM channel `channel` and
    /// exchange INIT. After this returns, the session is ready for commands.
    pub fn open(mac: &str, channel: u8) -> Result<Self, SessionError> {
        let stream = RfcommStream::connect(mac, channel, Duration::from_millis(250))?;
        let mut s = Self {
            stream,
            accum: Vec::with_capacity(2048),
            next_seq: 0,
            ncasm_sensitivity: None,
            sidetone_slot: None,
        };
        s.request(
            DT_DATA_MDR,
            &[0x00, 0x00],
            |f| f.data_type == DT_DATA_MDR && f.payload.first() == Some(&0x01),
            Duration::from_millis(3000),
            "INIT reply",
        )?;
        Ok(s)
    }

    /// Send a request and wait for a frame matching `accept`. Other frames
    /// are acknowledged and dropped, as is anything that arrives before the
    /// headset acknowledges the request: it was queued while the session was
    /// idle and describes an older state.
    pub(crate) fn request(
        &mut self,
        data_type: u8,
        payload: &[u8],
        accept: impl Fn(&Frame) -> bool,
        timeout: Duration,
        what: &'static str,
    ) -> Result<Frame, SessionError> {
        let f = Frame {
            data_type,
            seq: self.next_seq,
            payload: payload.to_vec(),
        };
        self.stream.write_all(&f.encode())?;

        let started = Instant::now();
        let mut buf = [0u8; 256];
        let mut acknowledged = false;
        while started.elapsed() < timeout {
            let n = self.stream.read(&mut buf)?;
            self.accum.extend_from_slice(&buf[..n]);
            while let Some(frame) = pop_frame(&mut self.accum) {
                if frame.data_type == DT_ACK {
                    acknowledged |= frame.seq == f.seq ^ 1;
                    self.next_seq = frame.seq;
                } else {
                    self.stream.write_all(&Frame::ack(&frame).encode())?;
                }
                if acknowledged && accept(&frame) {
                    return Ok(frame);
                }
            }
        }
        Err(SessionError::Timeout { what })
    }

    /// Send `payload` and return the body of the DATA_MDR reply that starts
    /// with `[opcode, sub]`.
    pub(crate) fn call(
        &mut self,
        payload: &[u8],
        reply: [u8; 2],
        what: &'static str,
    ) -> Result<Vec<u8>, SessionError> {
        self.call_typed(DT_DATA_MDR, payload, reply, what)
    }

    /// Like `call`, for commands in the second message table.
    pub(crate) fn call_table2(
        &mut self,
        payload: &[u8],
        reply: [u8; 2],
        what: &'static str,
    ) -> Result<Vec<u8>, SessionError> {
        self.call_typed(DT_DATA_MDR_NO2, payload, reply, what)
    }

    fn call_typed(
        &mut self,
        data_type: u8,
        payload: &[u8],
        reply: [u8; 2],
        what: &'static str,
    ) -> Result<Vec<u8>, SessionError> {
        self.request(
            data_type,
            payload,
            |f| f.data_type == data_type && f.payload.starts_with(&reply),
            Duration::from_millis(2000),
            what,
        )
        .map(|f| f.payload)
    }

    /// Send `payload` and wait only until the headset acknowledges it.
    pub(crate) fn send(&mut self, payload: &[u8], what: &'static str) -> Result<(), SessionError> {
        self.request(
            DT_DATA_MDR,
            payload,
            |f| f.data_type == DT_ACK,
            Duration::from_millis(2000),
            what,
        )
        .map(drop)
    }

    pub fn get_ncasm(&mut self) -> Result<NcasmState, SessionError> {
        let body = self.call(
            &[OP_NCASM_GET, NCASM_SUB],
            [OP_NCASM_GET_REPLY, NCASM_SUB],
            "NCASM GET reply",
        )?;
        self.ncasm_sensitivity = body.get(8).copied();
        Ok(NcasmState::decode(&body)?)
    }

    pub fn set_ncasm(&mut self, state: NcasmState) -> Result<NcasmState, SessionError> {
        if self.ncasm_sensitivity.is_none() {
            self.get_ncasm()?;
        }
        let mut payload = state.encode_set();
        payload[8] = self.ncasm_sensitivity.unwrap_or(0);
        match self.call(&payload, [OP_NCASM_NOTIFY, NCASM_SUB], "NCASM notify") {
            Ok(body) => Ok(NcasmState::decode(&body)?),
            // A write that changes nothing may not be announced.
            Err(SessionError::Timeout { .. }) => self.get_ncasm(),
            Err(e) => Err(e),
        }
    }
}

/// Pop the next valid frame from `accum`, discarding garbage and corrupt
/// frames. Returns None if more bytes are needed.
fn pop_frame(accum: &mut Vec<u8>) -> Option<Frame> {
    loop {
        let start = accum.iter().position(|&b| b == SOF).unwrap_or(accum.len());
        accum.drain(..start);
        let end = accum.iter().position(|&b| b == EOF)?;
        let decoded = Frame::decode(&accum[..=end]);
        accum.drain(..=end);
        if let Ok((frame, _)) = decoded {
            return Some(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pop_frame_skips_garbage_and_waits_for_partial_frames() {
        let good = Frame::init_request(1);
        // Noise, a truncated frame, then a valid frame split across two reads.
        let mut accum = vec![0xaa, SOF, 0x01, EOF];
        let bytes = good.encode();
        accum.extend_from_slice(&bytes[..4]);
        assert_eq!(pop_frame(&mut accum), None);
        accum.extend_from_slice(&bytes[4..]);
        assert_eq!(pop_frame(&mut accum), Some(good));
        assert!(accum.is_empty());
    }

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
