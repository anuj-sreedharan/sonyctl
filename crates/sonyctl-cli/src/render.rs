#[cfg(target_os = "linux")]
use sonyctl_core::BatteryDiagnosis;
use sonyctl_core::{diagnose, HeadsetSnapshot};

pub fn human(snap: &HeadsetSnapshot) {
    println!("== {} ==", snap.label());
    println!("  path:           {}", snap.object_path);
    println!(
        "  address:        {}",
        snap.address.as_deref().unwrap_or("?")
    );
    println!(
        "  connected:      {}    paired: {}    trusted: {}",
        fmt_bool(snap.connected),
        fmt_bool(snap.paired),
        fmt_bool(snap.trusted),
    );
    if let (Some(p), Some(c)) = (&snap.pipewire_profile, &snap.pipewire_codec) {
        println!("  pipewire:       profile={p}  codec={c}");
    } else if let Some(p) = &snap.pipewire_profile {
        println!("  pipewire:       profile={p}");
    }
    #[cfg(target_os = "linux")]
    println!(
        "  adapter:        BatteryProviderManager1={}    experimental={}",
        snap.adapter.battery_provider_manager_present,
        snap.adapter.experimental_features.len(),
    );
    match &snap.battery {
        Some(b) => println!(
            "  battery:        {}%   source={:?}{}",
            b.percent,
            b.source,
            if b.approximate { "  (approx)" } else { "" }
        ),
        None => {
            println!("  battery:        (none) — {:?}", snap.battery_diagnosis);
            println!(
                "  hint:           {}",
                diagnose::hint(snap.battery_diagnosis)
            );
        }
    }
    if !snap.errors.is_empty() {
        println!("  backend errors:");
        for e in &snap.errors {
            println!("    {}: {}", e.backend, e.message);
        }
    }
}

pub fn explain(snap: &HeadsetSnapshot) {
    human(snap);
    println!();
    println!("Diagnosis trace:");
    #[cfg(target_os = "macos")]
    println!("  - {}", diagnose::hint(snap.battery_diagnosis));
    if snap.connected != Some(true) {
        println!("  - device is not Connected → connect headset and retry");
    }
    #[cfg(target_os = "linux")]
    if !snap.adapter.battery_provider_manager_present {
        println!("  - org.bluez.BatteryProviderManager1 NOT exposed");
        println!("    fix: enable bluetoothd --experimental persistently");
        println!("         (sudo systemctl edit bluetooth.service → ExecStart=/usr/lib/bluetooth/bluetoothd --experimental)");
        println!("    then: systemctl --user restart wireplumber");
    }
    #[cfg(target_os = "linux")]
    if matches!(
        snap.battery_diagnosis,
        BatteryDiagnosis::CurrentProfileIsA2dpOnly
    ) {
        println!("  - PipeWire profile is A2DP — battery is published via HFP path");
        println!(
            "    try: sonyctl set-profile --mac {} headset-head-unit-msbc",
            snap.address.as_deref().unwrap_or("<MAC>")
        );
    }
}

fn fmt_bool(b: Option<bool>) -> &'static str {
    match b {
        Some(true) => "yes",
        Some(false) => "no",
        None => "?",
    }
}
