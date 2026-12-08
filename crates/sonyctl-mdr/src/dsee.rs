//! DSEE upscaling. See `docs/MDR_PROBE_RESULTS.md` §14.

use std::time::Duration;

use thiserror::Error;

use crate::commands::{Session, SessionError};

const DSEE_SUB: u8 = 0x01;
const OP_CAPABILITY: u8 = 0xe0;
const OP_STATUS: u8 = 0xe2;
const OP_GET: u8 = 0xe6;
const OP_SET: u8 = 0xe8;

const EFFECT_SUB: u8 = 0x03;
const OP_EFFECT: u8 = 0x12;

const CONFIRM_READS: u32 = 10;
const CONFIRM_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DseeError {
    #[error("malformed DSEE reply")]
    Malformed,
    #[error("DSEE cannot be changed right now")]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dsee {
    /// Marketing name of the variant this headset has.
    pub name: &'static str,
    /// The setting can be changed now.
    pub available: bool,
    /// Switched on; the headset then applies it when the audio allows.
    pub enabled: bool,
    /// Being applied to the current audio.
    pub active: bool,
}

/// The value byte of a `[opcode, sub, value]` reply.
fn value(body: &[u8]) -> Result<u8, DseeError> {
    body.get(2).copied().ok_or(DseeError::Malformed)
}

fn decode(kind: &[u8], status: &[u8], setting: &[u8], effect: &[u8]) -> Result<Dsee, DseeError> {
    Ok(Dsee {
        name: match value(kind)? {
            0 => "DSEE HX",
            2 => "DSEE Extreme",
            3 => "DSEE Ultimate",
            _ => "DSEE",
        },
        available: value(status)? == 0,
        enabled: value(setting)? == 1,
        // [0x13, sub, kind, 0 = off / 1 = applied / 2 = not applicable]
        active: *effect.get(3).ok_or(DseeError::Malformed)? == 1,
    })
}

impl Session {
    fn dsee_call(&mut self, opcode: u8, what: &'static str) -> Result<Vec<u8>, SessionError> {
        self.call(&[opcode, DSEE_SUB], [opcode + 1, DSEE_SUB], what)
    }

    pub fn dsee(&mut self) -> Result<Dsee, SessionError> {
        let kind = self.dsee_call(OP_CAPABILITY, "DSEE capability")?;
        let status = self.dsee_call(OP_STATUS, "DSEE status")?;
        let setting = self.dsee_call(OP_GET, "DSEE setting")?;
        let effect = self.call(
            &[OP_EFFECT, EFFECT_SUB],
            [OP_EFFECT + 1, EFFECT_SUB],
            "DSEE effect",
        )?;
        Ok(decode(&kind, &status, &setting, &effect)?)
    }

    pub fn set_dsee(&mut self, enabled: bool) -> Result<(), SessionError> {
        let status = self.dsee_call(OP_STATUS, "DSEE status")?;
        if value(&status)? != 0 {
            return Err(DseeError::Unavailable.into());
        }
        let wanted = u8::from(enabled);
        self.send(&[OP_SET, DSEE_SUB, wanted], "DSEE SET acknowledgement")?;
        for _ in 0..CONFIRM_READS {
            let setting = self.dsee_call(OP_GET, "DSEE setting")?;
            if value(&setting)? == wanted {
                return Ok(());
            }
            std::thread::sleep(CONFIRM_INTERVAL);
        }
        Err(SessionError::Timeout {
            what: "the DSEE change to take effect",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_live_replies() {
        // Captured from a WH-1000XM6 with DSEE on and playing over AAC.
        let dsee = decode(
            &[0xe1, 1, 2],
            &[0xe3, 1, 0],
            &[0xe7, 1, 1],
            &[0x13, 3, 2, 1],
        );
        assert_eq!(
            dsee,
            Ok(Dsee {
                name: "DSEE Extreme",
                available: true,
                enabled: true,
                active: true,
            })
        );
    }

    #[test]
    fn enabled_is_distinct_from_active() {
        let dsee = decode(
            &[0xe1, 1, 2],
            &[0xe3, 1, 1],
            &[0xe7, 1, 1],
            &[0x13, 3, 2, 2],
        )
        .unwrap();
        assert!(dsee.enabled && !dsee.active && !dsee.available);
    }

    #[test]
    fn short_replies_are_errors() {
        let ok = [0, 1, 0, 0];
        assert!(decode(&ok[..2], &ok, &ok, &ok).is_err());
        assert!(decode(&ok, &ok, &ok, &ok[..3]).is_err());
    }
}
