//! WH-1000XM6 equalizer (EQEBB, inquired type `PRESET_EQ_AND_ERRORCODE`).
//!
//! The headset advertises its presets, band count and band frequencies; only
//! advertised presets are ever written. See `docs/MDR_PROBE_RESULTS.md` §11.

use std::time::Duration;

use thiserror::Error;

use crate::commands::{Session, SessionError};

const EQ_SUB: u8 = 0x04;
const OP_CAPABILITY: u8 = 0x50;
const OP_STATUS: u8 = 0x52;
const OP_GET: u8 = 0x56;
const OP_GET_REPLY: u8 = 0x57;
const OP_SET: u8 = 0x58;
const OP_BAND_INFO: u8 = 0x5a;

const CONFIRM_READS: u32 = 10;
const CONFIRM_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EqError {
    #[error("malformed equalizer reply")]
    Malformed,
    #[error("equalizer is unavailable {0}")]
    Unavailable(&'static str),
    #[error("the headset does not offer preset {0}")]
    UnknownPreset(EqPreset),
    #[error("{0} is a fixed preset; select a custom preset to change bands")]
    NotCustomizable(EqPreset),
    #[error("expected {expected} equalizer bands between -{limit} and +{limit}")]
    InvalidBands { expected: usize, limit: i8 },
}

/// A preset ID as used on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EqPreset(pub u8);

impl EqPreset {
    /// True for the user-editable slots (Custom, Custom 1, Custom 2, …).
    pub fn is_custom(self) -> bool {
        matches!(self.0, 0xa0..=0xa5)
    }
}

/// The XM6 reports empty preset names, so labels are ours.
impl std::fmt::Display for EqPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.0 {
            0x00 => "Off",
            0x20 => "Game",
            0x30 => "Heavy",
            0x31 => "Clear",
            0x32 => "Hard",
            0x33 => "Soft",
            0xa0 => "Custom",
            id @ 0xa1..=0xa5 => return write!(f, "Custom {}", id - 0xa0),
            id => return write!(f, "Preset {id:#04x}"),
        };
        f.write_str(name)
    }
}

/// What the headset supports. Constant for a given device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqCapability {
    pub presets: Vec<EqPreset>,
    /// Centre frequency of each band in Hz, low to high.
    pub frequencies: Vec<u16>,
    /// Bands range over `-limit..=limit`.
    pub limit: i8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqState {
    pub preset: EqPreset,
    pub bands: Vec<i8>,
}

impl EqCapability {
    fn decode(capability: &[u8], band_info: &[u8]) -> Result<Self, EqError> {
        let [_, _, bands, steps, count, rest @ ..] = capability else {
            return Err(EqError::Malformed);
        };
        if !(3..=255).contains(steps) || steps % 2 == 0 {
            return Err(EqError::Malformed);
        }
        let mut rest = rest;
        let mut presets = Vec::new();
        for _ in 0..*count {
            // [id, name length, name…]
            let [id, name_len, tail @ ..] = rest else {
                return Err(EqError::Malformed);
            };
            presets.push(EqPreset(*id));
            rest = tail.get(*name_len as usize..).ok_or(EqError::Malformed)?;
        }
        // [opcode, sub, count, then per band: unit (1 = Hz), value u16 BE]
        let info = band_info.get(3..).ok_or(EqError::Malformed)?;
        if band_info[2] != *bands
            || info.len() != *bands as usize * 3
            || info.chunks(3).any(|band| band[0] != 1)
        {
            return Err(EqError::Malformed);
        }
        Ok(Self {
            presets,
            frequencies: info
                .chunks(3)
                .map(|band| u16::from_be_bytes([band[1], band[2]]))
                .collect(),
            limit: ((steps - 1) / 2) as i8,
        })
    }

    fn decode_state(&self, body: &[u8]) -> Result<EqState, EqError> {
        let [_, _, preset, count, steps @ ..] = body else {
            return Err(EqError::Malformed);
        };
        let max = self.limit as u8 * 2;
        if steps.len() != *count as usize
            || steps.len() != self.frequencies.len()
            || steps.iter().any(|&step| step > max)
        {
            return Err(EqError::Malformed);
        }
        Ok(EqState {
            preset: EqPreset(*preset),
            bands: steps.iter().map(|&step| step as i8 - self.limit).collect(),
        })
    }

    /// `bands: None` selects a preset; `Some` also rewrites a custom slot.
    fn encode_set(&self, preset: EqPreset, bands: Option<&[i8]>) -> Result<Vec<u8>, EqError> {
        if !self.presets.contains(&preset) {
            return Err(EqError::UnknownPreset(preset));
        }
        let mut payload = vec![OP_SET, EQ_SUB, preset.0];
        let Some(bands) = bands else {
            payload.push(0);
            return Ok(payload);
        };
        if !preset.is_custom() {
            return Err(EqError::NotCustomizable(preset));
        }
        if bands.len() != self.frequencies.len()
            || bands
                .iter()
                .any(|b| !(-self.limit..=self.limit).contains(b))
        {
            return Err(EqError::InvalidBands {
                expected: self.frequencies.len(),
                limit: self.limit,
            });
        }
        payload.push(bands.len() as u8);
        payload.extend(bands.iter().map(|band| (band + self.limit) as u8));
        Ok(payload)
    }
}

/// `[0x53, sub, 0 = enabled, reason count, reasons…]`
fn check_status(body: &[u8]) -> Result<(), EqError> {
    match body {
        [_, _, 0, ..] => Ok(()),
        [_, _, _, reasons @ ..] => Err(EqError::Unavailable(match reasons.get(1) {
            Some(0) => "during a call",
            Some(1) => "in demo mode",
            Some(2) => "in the current listening mode; switch it to Standard in Sound Connect",
            _ => "right now",
        })),
        _ => Err(EqError::Malformed),
    }
}

impl Session {
    pub fn eq_capability(&mut self) -> Result<EqCapability, SessionError> {
        let capability = self.call(
            &[OP_CAPABILITY, EQ_SUB, 0],
            [OP_CAPABILITY + 1, EQ_SUB],
            "EQ capability",
        )?;
        let info = self.call(
            &[OP_BAND_INFO, EQ_SUB],
            [OP_BAND_INFO + 1, EQ_SUB],
            "EQ band info",
        )?;
        Ok(EqCapability::decode(&capability, &info)?)
    }

    pub fn get_eq(&mut self, capability: &EqCapability) -> Result<EqState, SessionError> {
        let body = self.call(&[OP_GET, EQ_SUB], [OP_GET_REPLY, EQ_SUB], "EQ GET reply")?;
        Ok(capability.decode_state(&body)?)
    }

    /// Select `preset`, and store `bands` in it if given (custom slots only).
    pub fn set_eq(
        &mut self,
        capability: &EqCapability,
        preset: EqPreset,
        bands: Option<&[i8]>,
    ) -> Result<EqState, SessionError> {
        let payload = capability.encode_set(preset, bands)?;
        let status = self.call(&[OP_STATUS, EQ_SUB], [OP_STATUS + 1, EQ_SUB], "EQ status")?;
        check_status(&status)?;
        self.send(&payload, "EQ SET acknowledgement")?;
        // The headset announces preset changes but not band changes within
        // the active preset, so confirm by reading the result back.
        for _ in 0..CONFIRM_READS {
            let state = self.get_eq(capability)?;
            if state.preset == preset && bands.map_or(true, |bands| state.bands == bands) {
                return Ok(state);
            }
            std::thread::sleep(CONFIRM_INTERVAL);
        }
        Err(SessionError::Timeout {
            what: "the equalizer change to take effect",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replies captured from a live WH-1000XM6 on 2026-12-08.
    const CAPABILITY: &str = "51040a0d09000030003100320033002000a000a100a200";
    const BAND_INFO: &str = "5b040a01001f01003f01007d0100fa0101f40103e80107d0010fa0011f40013e80";
    const HARD: &str = "5704320a0a0a0505060606080809";

    fn capability() -> EqCapability {
        EqCapability::decode(
            &hex::decode(CAPABILITY).unwrap(),
            &hex::decode(BAND_INFO).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn decodes_live_capability_and_state() {
        let c = capability();
        let names: Vec<String> = c.presets.iter().map(ToString::to_string).collect();
        assert_eq!(
            names,
            ["Off", "Heavy", "Clear", "Hard", "Soft", "Game", "Custom", "Custom 1", "Custom 2"]
        );
        assert_eq!(
            c.frequencies,
            [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
        );
        assert_eq!(c.limit, 6);
        let state = c.decode_state(&hex::decode(HARD).unwrap()).unwrap();
        assert_eq!(state.preset, EqPreset(0x32));
        assert_eq!(state.bands, [4, 4, -1, -1, 0, 0, 0, 2, 2, 3]);
    }

    #[test]
    fn encodes_preset_selection_and_custom_bands() {
        let c = capability();
        assert_eq!(
            c.encode_set(EqPreset(0x31), None).unwrap(),
            [0x58, 4, 0x31, 0]
        );
        let bands = [-6, 6, 0, 0, 0, 0, 0, 0, 0, 1];
        assert_eq!(
            c.encode_set(EqPreset(0xa0), Some(&bands)).unwrap(),
            [0x58, 4, 0xa0, 10, 0, 12, 6, 6, 6, 6, 6, 6, 6, 7]
        );
    }

    #[test]
    fn refuses_writes_the_headset_did_not_advertise() {
        let c = capability();
        let flat = [0; 10];
        assert!(matches!(
            c.encode_set(EqPreset(0x16), None),
            Err(EqError::UnknownPreset(_))
        ));
        assert!(matches!(
            c.encode_set(EqPreset(0x32), Some(&flat)),
            Err(EqError::NotCustomizable(_))
        ));
        for bad in [&flat[..9], &[7, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[-128; 10]] {
            assert!(matches!(
                c.encode_set(EqPreset(0xa0), Some(bad)),
                Err(EqError::InvalidBands { .. })
            ));
        }
    }

    #[test]
    fn truncated_replies_are_errors_not_panics() {
        let (cap, info) = (
            hex::decode(CAPABILITY).unwrap(),
            hex::decode(BAND_INFO).unwrap(),
        );
        for n in 0..cap.len() {
            assert!(EqCapability::decode(&cap[..n], &info).is_err());
        }
        for n in 0..info.len() {
            assert!(EqCapability::decode(&cap, &info[..n]).is_err());
        }
        let state = hex::decode(HARD).unwrap();
        for n in 0..state.len() {
            assert!(capability().decode_state(&state[..n]).is_err());
        }
    }

    #[test]
    fn status_explains_why_eq_is_locked() {
        assert_eq!(check_status(&[0x53, 4, 0, 0]), Ok(()));
        assert_eq!(
            check_status(&[0x53, 4, 1, 1, 0]),
            Err(EqError::Unavailable("during a call"))
        );
        assert!(check_status(&[0x53, 4, 1]).is_err());
        assert!(check_status(&[]).is_err());
    }
}
