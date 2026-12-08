use crate::model::{BatteryDiagnosis, HeadsetSnapshot, ProfileKind};

/// HFP/HSP UUIDs (Classic Bluetooth profiles that carry HF battery).
const UUID_HSP: &str = "00001108-0000-1000-8000-00805f9b34fb";
const UUID_HANDSFREE: &str = "0000111e-0000-1000-8000-00805f9b34fb";

/// Decide what to display when battery is missing. The order matters:
/// the most actionable cause must be reported first.
pub fn diagnose(snap: &HeadsetSnapshot) -> BatteryDiagnosis {
    if snap.battery.is_some() {
        return BatteryDiagnosis::Available;
    }
    if snap.connected != Some(true) {
        return BatteryDiagnosis::DeviceDisconnected;
    }
    if !snap.adapter.battery_provider_manager_present {
        return BatteryDiagnosis::BatteryProviderAvailableButNoProviderObject;
    }
    let in_a2dp = snap
        .pipewire_profile
        .as_deref()
        .map(|p| crate::model::Profile::classify(p) == ProfileKind::A2dpSink)
        .unwrap_or(false);
    if in_a2dp {
        return BatteryDiagnosis::CurrentProfileIsA2dpOnly;
    }
    let has_hfp = snap
        .uuids
        .iter()
        .any(|u| u == UUID_HSP || u == UUID_HANDSFREE);
    if has_hfp {
        return BatteryDiagnosis::BlueZBattery1Missing;
    }
    BatteryDiagnosis::Unknown
}

/// One-line user-facing hint for a diagnosis.
pub fn hint(d: BatteryDiagnosis) -> &'static str {
    use BatteryDiagnosis::*;
    match d {
        Available => "battery is available",
        DeviceDisconnected => "connect the headset",
        BatteryProviderAvailableButNoProviderObject => {
            "enable `bluetoothd --experimental` and restart wireplumber"
        }
        CurrentProfileIsA2dpOnly => {
            "switch the audio profile to headset-head-unit (HFP) at least once"
        }
        BlueZBattery1Missing => {
            "HFP is up but no battery — capture btmon and look for +IPHONEACCEV / +BIEV"
        }
        UPowerNoMatchingDevice => "UPower has no entry; battery is in BlueZ Battery1 only",
        GattBatteryServiceMissing => "GATT Battery Service is absent (XM6 is BR/EDR-only)",
        UnsupportedByCurrentLinuxStack => "no known battery path on this stack",
        MacOSBatteryUnavailable => "macOS has not reported a battery level for this headset",
        Unknown => "no rule matched — see `sonyctl explain` for trace",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AdapterContext, BatteryReading, BatterySource};

    fn snap_with(connected: bool, bpmm: bool, profile: Option<&str>, uuids: &[&str]) -> HeadsetSnapshot {
        let mut s = HeadsetSnapshot::new("/test");
        s.connected = Some(connected);
        s.adapter = AdapterContext {
            battery_provider_manager_present: bpmm,
            ..Default::default()
        };
        s.pipewire_profile = profile.map(String::from);
        s.uuids = uuids.iter().map(|s| s.to_string()).collect();
        s
    }

    #[test]
    fn battery_present_short_circuits_to_available() {
        let mut s = snap_with(true, true, Some("a2dp-sink"), &[]);
        s.battery = Some(BatteryReading {
            percent: 78,
            source: BatterySource::BlueZBattery1,
            approximate: false,
        });
        assert_eq!(diagnose(&s), BatteryDiagnosis::Available);
    }

    #[test]
    fn disconnected_beats_everything() {
        let s = snap_with(false, true, Some("headset-head-unit"), &[UUID_HANDSFREE]);
        assert_eq!(diagnose(&s), BatteryDiagnosis::DeviceDisconnected);
    }

    #[test]
    fn no_provider_manager_is_top_actionable() {
        let s = snap_with(true, false, Some("headset-head-unit"), &[UUID_HANDSFREE]);
        assert_eq!(
            diagnose(&s),
            BatteryDiagnosis::BatteryProviderAvailableButNoProviderObject
        );
    }

    #[test]
    fn a2dp_only_when_provider_ok() {
        let s = snap_with(true, true, Some("a2dp-sink"), &[UUID_HANDSFREE]);
        assert_eq!(diagnose(&s), BatteryDiagnosis::CurrentProfileIsA2dpOnly);
    }

    #[test]
    fn hfp_capable_no_battery_falls_to_battery1_missing() {
        let s = snap_with(true, true, Some("headset-head-unit"), &[UUID_HANDSFREE]);
        assert_eq!(diagnose(&s), BatteryDiagnosis::BlueZBattery1Missing);
    }

    #[test]
    fn no_rules_match_yields_unknown() {
        let s = snap_with(true, true, None, &[]);
        assert_eq!(diagnose(&s), BatteryDiagnosis::Unknown);
    }
}
