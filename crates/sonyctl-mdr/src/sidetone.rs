//! Sidetone, called "Capture Voice During a Phone Call" in Sound Connect. See
//! `docs/MDR_PROBE_RESULTS.md` §15.
//!
//! The headset keeps it in one of its general-setting slots, which it names,
//! so the slot is looked up once per session.

use thiserror::Error;

use crate::commands::{Session, SessionError};

const OP_CAPABILITY: u8 = 0xd0;
const OP_STATUS: u8 = 0xd2;
const OP_GET: u8 = 0xd6;
const OP_SET: u8 = 0xd8;
const OP_NOTIFY: u8 = 0xd9;

/// General-setting slots, assigned from the first.
const SLOTS: [u8; 4] = [0xd1, 0xd2, 0xd3, 0xd4];
const KEY: &[u8] = b"SIDETONE_SETTING";
const BOOLEAN: u8 = 0x00;
/// Ask for the setting's key rather than text in a display language.
const NO_LANGUAGE: u8 = 0x00;
// Sony's on/off bytes: 0 means on.
const ON: u8 = 0x00;
const OFF: u8 = 0x01;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SidetoneError {
    #[error("this headset has no sidetone setting")]
    Unsupported,
    #[error("malformed sidetone reply")]
    Malformed,
    #[error("sidetone cannot be changed right now")]
    Unavailable,
    #[error("the headset did not apply the sidetone change")]
    NotApplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sidetone {
    /// The setting can be changed now.
    pub available: bool,
    /// Your own voice is played back to you during calls.
    pub enabled: bool,
}

/// Whether a `[0xd1, slot, type, format, len, subject, len, summary]`
/// capability reply describes the sidetone switch.
fn is_sidetone(capability: &[u8]) -> bool {
    let subject = capability
        .get(4)
        .and_then(|&len| capability.get(5..5 + usize::from(len)));
    capability.get(2) == Some(&BOOLEAN) && subject == Some(KEY)
}

/// The value of a `[opcode, slot, type, value]` reply.
fn value(body: &[u8]) -> Result<bool, SidetoneError> {
    match body {
        [_, _, BOOLEAN, ON, ..] => Ok(true),
        [_, _, BOOLEAN, OFF, ..] => Ok(false),
        _ => Err(SidetoneError::Malformed),
    }
}

/// Whether a `[0xd3, slot, status]` reply allows changes.
fn available(status: &[u8]) -> Result<bool, SidetoneError> {
    status
        .get(2)
        .map(|&s| s == 0)
        .ok_or(SidetoneError::Malformed)
}

impl Session {
    fn sidetone_slot(&mut self) -> Result<u8, SessionError> {
        if let Some(slot) = self.sidetone_slot {
            return Ok(slot);
        }
        for slot in SLOTS {
            let capability = match self.call(
                &[OP_CAPABILITY, slot, NO_LANGUAGE],
                [OP_CAPABILITY + 1, slot],
                "general setting capability",
            ) {
                Ok(capability) => capability,
                // An unused slot is acknowledged but not answered.
                Err(SessionError::Timeout { .. }) => break,
                Err(e) => return Err(e),
            };
            if is_sidetone(&capability) {
                self.sidetone_slot = Some(slot);
                return Ok(slot);
            }
        }
        Err(SidetoneError::Unsupported.into())
    }

    fn sidetone_call(&mut self, opcode: u8, slot: u8) -> Result<Vec<u8>, SessionError> {
        self.call(&[opcode, slot], [opcode + 1, slot], "sidetone reply")
    }

    pub fn sidetone(&mut self) -> Result<Sidetone, SessionError> {
        let slot = self.sidetone_slot()?;
        let status = self.sidetone_call(OP_STATUS, slot)?;
        let setting = self.sidetone_call(OP_GET, slot)?;
        Ok(Sidetone {
            available: available(&status)?,
            enabled: value(&setting)?,
        })
    }

    pub fn set_sidetone(&mut self, enabled: bool) -> Result<(), SessionError> {
        let slot = self.sidetone_slot()?;
        if !available(&self.sidetone_call(OP_STATUS, slot)?)? {
            return Err(SidetoneError::Unavailable.into());
        }
        let wanted = if enabled { ON } else { OFF };
        let reply = match self.call(
            &[OP_SET, slot, BOOLEAN, wanted],
            [OP_NOTIFY, slot],
            "sidetone notify",
        ) {
            Ok(reply) => reply,
            // A write that changes nothing may not be announced.
            Err(SessionError::Timeout { .. }) => self.sidetone_call(OP_GET, slot)?,
            Err(e) => return Err(e),
        };
        if value(&reply)? == enabled {
            Ok(())
        } else {
            Err(SidetoneError::NotApplied.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_sidetone_slot_by_its_key() {
        // Slots 1 and 3 as reported by a WH-1000XM6.
        assert!(is_sidetone(
            b"\xd1\xd1\x00\x01\x10SIDETONE_SETTING\x18SIDETONE_SETTING_SUMMARY"
        ));
        assert!(!is_sidetone(b"\xd1\xd3\x00\x01\x13TOUCH_PANEL_SETTING\x00"));
        // A list setting with the same key is not the switch.
        assert!(!is_sidetone(b"\xd1\xd1\x01\x01\x10SIDETONE_SETTING\x00"));
    }

    #[test]
    fn truncated_capabilities_do_not_match() {
        assert!(!is_sidetone(b"\xd1\xd1\x00\x01\x10SIDETONE"));
        assert!(!is_sidetone(&[0xd1, 0xd1]));
    }

    #[test]
    fn decodes_live_replies() {
        assert_eq!(value(&[0xd7, 0xd1, 0x00, 0x01]), Ok(false));
        assert_eq!(value(&[0xd9, 0xd1, 0x00, 0x00]), Ok(true));
        assert_eq!(available(&[0xd3, 0xd1, 0x00]), Ok(true));
        assert_eq!(available(&[0xd3, 0xd1, 0x01]), Ok(false));
    }

    #[test]
    fn rejects_malformed_replies() {
        assert!(value(&[0xd7, 0xd1, 0x00]).is_err());
        assert!(value(&[0xd7, 0xd1, 0x01, 0x00]).is_err());
        assert!(value(&[0xd7, 0xd1, 0x00, 0x02]).is_err());
        assert!(available(&[0xd3, 0xd1]).is_err());
    }
}
