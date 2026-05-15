//! Pure-string icon picker. We use Adwaita symbolic icon names; GTK looks
//! them up in the standard icon theme.

use sonyctl_core::HeadsetSnapshot;

/// Adwaita symbolic battery icon name for a snapshot.
pub fn battery_icon(snap: &HeadsetSnapshot) -> &'static str {
    let Some(b) = snap.battery.as_ref() else {
        return "battery-missing-symbolic";
    };
    match b.percent {
        0..=10 => "battery-empty-symbolic",
        11..=30 => "battery-caution-symbolic",
        31..=50 => "battery-low-symbolic",
        51..=80 => "battery-good-symbolic",
        _ => "battery-full-symbolic",
    }
}

/// Single-line tooltip for the tray icon: "WH-1000XM6 — 78% — A2DP/LDAC".
pub fn tray_tooltip(snap: &HeadsetSnapshot) -> String {
    let mut parts = vec![snap.label().to_string()];
    if let Some(b) = snap.battery.as_ref() {
        parts.push(format!("{}%", b.percent));
    } else if snap.connected != Some(true) {
        parts.push("disconnected".into());
    } else {
        parts.push("battery —".into());
    }
    if let (Some(p), Some(c)) = (&snap.pipewire_profile, &snap.pipewire_codec) {
        parts.push(format!("{p}/{c}"));
    } else if let Some(p) = &snap.pipewire_profile {
        parts.push(p.clone());
    }
    parts.join(" — ")
}
