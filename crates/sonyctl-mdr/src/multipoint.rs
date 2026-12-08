//! Active codec and multipoint source switching. See
//! `docs/MDR_PROBE_RESULTS.md` §13.

use std::time::Duration;

use thiserror::Error;

use crate::commands::{Session, SessionError};

const CODEC_SUB: u8 = 0x02;
const OP_STATUS: u8 = 0x12;

// These opcodes belong to the second message table (data type 0x0e).
const DEVICES_SUB: u8 = 0x02;
const SWITCH_SUB: u8 = 0x01;
const OP_DEVICES: u8 = 0x36;
const OP_SWITCH: u8 = 0x3c;

const ADDRESS_LEN: usize = 17;
const CONFIRM_READS: u32 = 10;
const CONFIRM_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MultipointError {
    #[error("malformed device list")]
    Malformed,
    #[error("could not switch devices: {0}")]
    Refused(&'static str),
}

/// A device paired with the headset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub address: String,
    pub name: String,
    pub connected: bool,
    /// The headset is playing audio from this device.
    pub playing: bool,
    /// Bluetooth major device class (1 = computer, 2 = phone).
    pub major_class: u8,
}

/// `[opcode, sub, count, records…, playing status]`, where a record is
/// `[address ×17, status, class ×3, name length, name…]`. A non-zero status
/// means connected; the one matching the trailing byte is playing.
fn decode_devices(body: &[u8]) -> Result<Vec<Device>, MultipointError> {
    let [_, _, count, rest @ .., playing] = body else {
        return Err(MultipointError::Malformed);
    };
    let mut rest = rest;
    let mut devices = Vec::new();
    for _ in 0..*count {
        if rest.len() < ADDRESS_LEN + 5 {
            return Err(MultipointError::Malformed);
        }
        let (address, tail) = rest.split_at(ADDRESS_LEN);
        let name_end = 5 + tail[4] as usize;
        let name = tail.get(5..name_end).ok_or(MultipointError::Malformed)?;
        let address = std::str::from_utf8(address).map_err(|_| MultipointError::Malformed)?;
        devices.push(Device {
            address: address.to_owned(),
            name: String::from_utf8_lossy(name).into_owned(),
            connected: tail[0] != 0,
            playing: tail[0] != 0 && tail[0] == *playing,
            major_class: tail[2] & 0x1f,
        });
        rest = &tail[name_end..];
    }
    if rest.is_empty() {
        Ok(devices)
    } else {
        Err(MultipointError::Malformed)
    }
}

/// `[0x3d, sub, result, address…]`
fn check_switch(body: &[u8]) -> Result<(), MultipointError> {
    Err(MultipointError::Refused(match body.get(2) {
        Some(0) => return Ok(()),
        Some(2) => "a call is in progress",
        Some(3) => "the device is not connected for audio",
        Some(4) => "a voice assistant is active",
        _ => "the headset refused",
    }))
}

fn codec_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0x01 => "SBC",
        0x02 => "AAC",
        0x10 => "LDAC",
        0x20 => "aptX",
        0x21 => "aptX HD",
        0x30 => "LC3",
        _ => return None,
    })
}

impl Session {
    /// The codec in use, or None while it is unsettled or unrecognised.
    pub fn codec(&mut self) -> Result<Option<&'static str>, SessionError> {
        let body = self.call(
            &[OP_STATUS, CODEC_SUB],
            [OP_STATUS + 1, CODEC_SUB],
            "codec status",
        )?;
        Ok(body.get(2).copied().and_then(codec_name))
    }

    /// Every device paired with the headset, connected or not.
    pub fn devices(&mut self) -> Result<Vec<Device>, SessionError> {
        let body = self.call_table2(
            &[OP_DEVICES, DEVICES_SUB],
            [OP_DEVICES + 1, DEVICES_SUB],
            "device list",
        )?;
        Ok(decode_devices(&body)?)
    }

    /// Play audio from `target`, which must already be connected.
    pub fn switch_to(&mut self, target: &Device) -> Result<(), SessionError> {
        let mut payload = vec![OP_SWITCH, SWITCH_SUB];
        payload.extend_from_slice(target.address.as_bytes());
        let body = self.call_table2(&payload, [OP_SWITCH + 1, SWITCH_SUB], "switch result")?;
        check_switch(&body)?;
        for _ in 0..CONFIRM_READS {
            if self
                .devices()?
                .iter()
                .any(|d| d.playing && d.address == target.address)
            {
                return Ok(());
            }
            std::thread::sleep(CONFIRM_INTERVAL);
        }
        Err(SessionError::Timeout {
            what: "the device switch to take effect",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same layout as a live WH-1000XM6 reply, with made-up devices.
    fn list() -> Vec<u8> {
        let mut body = vec![0x37, 2, 3];
        for (address, status, class, name) in [
            ("AA:BB:CC:DD:EE:01", 2, [0x38, 0x01, 0x0c], "Test’s Mac"),
            ("AA:BB:CC:DD:EE:02", 1, [0x7a, 0x02, 0x0c], "Phone"),
            ("AA:BB:CC:DD:EE:03", 0, [0xff; 3], "Tablet"),
        ] {
            body.extend_from_slice(address.as_bytes());
            body.push(status);
            body.extend_from_slice(&class);
            body.push(name.len() as u8);
            body.extend_from_slice(name.as_bytes());
        }
        body.push(2);
        body
    }

    #[test]
    fn decodes_connected_and_playing_devices() {
        let devices = decode_devices(&list()).unwrap();
        let summary: Vec<_> = devices
            .iter()
            .map(|d| (d.name.as_str(), d.connected, d.playing))
            .collect();
        assert_eq!(
            summary,
            [
                ("Test’s Mac", true, true),
                ("Phone", true, false),
                ("Tablet", false, false)
            ]
        );
        assert_eq!((devices[0].major_class, devices[1].major_class), (1, 2));
        assert_eq!(devices[1].address, "AA:BB:CC:DD:EE:02");
    }

    #[test]
    fn idle_headset_has_no_playing_device() {
        let mut body = list();
        *body.last_mut().unwrap() = 0;
        assert!(decode_devices(&body).unwrap().iter().all(|d| !d.playing));
    }

    #[test]
    fn truncated_lists_are_errors_not_panics() {
        let body = list();
        for n in 0..body.len() {
            assert!(decode_devices(&body[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn switch_results_explain_refusals() {
        assert_eq!(check_switch(&[0x3d, 1, 0]), Ok(()));
        assert_eq!(
            check_switch(&[0x3d, 1, 2]),
            Err(MultipointError::Refused("a call is in progress"))
        );
        assert!(check_switch(&[0x3d, 1]).is_err());
    }
}
