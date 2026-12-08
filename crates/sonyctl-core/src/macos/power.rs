//! macOS accessory power sources supplement Bluetooth System Information.
use crate::{BatteryReading, BatterySource, Error, HeadsetSnapshot, Result};
use std::time::Duration;

// pmset exposes names, not Bluetooth addresses. Only use an unambiguous name
// from the native paired-device inventory, and only for a connected device.
pub(crate) fn unique_name(devices: &[HeadsetSnapshot], mac: &str) -> Option<String> {
    let target = devices.iter().find(|d| d.address.as_deref() == Some(mac))?;
    if target.connected != Some(true) {
        return None;
    }
    let name = target.name.as_ref().filter(|name| !name.is_empty())?;
    (devices
        .iter()
        .filter(|d| d.name.as_ref() == Some(name))
        .count()
        == 1)
        .then(|| name.clone())
}

pub(super) async fn battery(name: &str) -> Result<Option<BatteryReading>> {
    let output = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::process::Command::new("/usr/bin/pmset")
            .args(["-g", "accps"])
            .env("LC_ALL", "C")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| Error::Subprocess {
        cmd: "pmset".into(),
        message: "accessory battery query timed out".into(),
    })??;
    if !output.status.success() {
        return Err(Error::Subprocess {
            cmd: "pmset".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(
        parse(&String::from_utf8_lossy(&output.stdout), name).map(|percent| BatteryReading {
            percent,
            source: BatterySource::MacOSPowerManagement,
            approximate: false,
        }),
    )
}

fn parse(output: &str, name: &str) -> Option<u8> {
    let mut matches = output.lines().filter_map(|line| {
        let line = line.trim().strip_prefix('-')?;
        let (label, status) = line.rsplit_once(" (id=")?;
        (label == name).then_some(status)
    });
    let status = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let (_, status) = status.split_once(')')?;
    if !status
        .split(';')
        .any(|field| field.trim().ends_with("present: true"))
    {
        return None;
    }
    let percent = status.trim().split_once('%')?.0.parse::<u8>().ok()?;
    (percent <= 100).then_some(percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_accessory_without_using_internal_battery() {
        let output = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=123)\t100%; charged; 0:00 remaining present: true\n -WH-1000XM6 (id=-123)\t42%; discharging present: true\n";
        // pmset's status text may combine the discharging state and presence.
        assert_eq!(parse(output, "WH-1000XM6"), Some(42));
        assert_eq!(parse(output, "WH-1000XM"), None);
    }

    #[test]
    fn rejects_missing_invalid_and_duplicate_readings() {
        for status in [
            "101%; discharging present: true",
            "-1%; discharging present: true",
            "unknown; discharging present: true",
            "42%; discharging present: false",
        ] {
            assert_eq!(
                parse(&format!(" -Headset (id=1)\t{status}"), "Headset"),
                None
            );
        }
        let row = " -Headset (id=1)\t42%; discharging present: true\n";
        assert_eq!(parse(&row.repeat(2), "Headset"), None);
        assert_eq!(
            parse(" -Headset (id=1)\t0%; discharging present: true", "Headset"),
            Some(0)
        );
    }

    #[test]
    fn rejects_ambiguous_or_disconnected_device_names() {
        let mut target = HeadsetSnapshot::new("macos://test");
        target.address = Some("AA:BB:CC:DD:EE:FF".into());
        target.name = Some("Headset".into());
        target.connected = Some(true);
        assert_eq!(
            unique_name(&[target.clone()], "AA:BB:CC:DD:EE:FF"),
            Some("Headset".into())
        );
        assert_eq!(
            unique_name(&[target.clone(), target.clone()], "AA:BB:CC:DD:EE:FF"),
            None
        );
        target.connected = Some(false);
        assert_eq!(unique_name(&[target], "AA:BB:CC:DD:EE:FF"), None);
    }
}
