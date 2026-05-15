use std::collections::HashMap;

use zvariant::OwnedValue;

use crate::model::{BatteryReading, BatterySource, HeadsetSnapshot};

/// Populate `snap.battery` from a Battery1 property bag.
pub fn populate(snap: &mut HeadsetSnapshot, props: &HashMap<String, OwnedValue>) {
    if let Some(v) = props.get("Percentage") {
        if let Ok(p) = u8::try_from(v.clone()) {
            snap.battery = Some(BatteryReading {
                percent: p,
                source: BatterySource::BlueZBattery1,
                approximate: false,
            });
        }
    }
}
