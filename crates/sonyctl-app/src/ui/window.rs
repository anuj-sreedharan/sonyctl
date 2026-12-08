//! Application window. Plain GTK4 (no libadwaita on this host).
//!
//! Layout:
//!
//!   ┌─ ApplicationWindow ───────────────────────────────────┐
//!   │ HeaderBar: title = device label                       │
//!   ├───────────────────────────────────────────────────────┤
//!   │ Status grid:                                          │
//!   │   battery / connection / profile / codec              │
//!   │ Action row: Connect / Disconnect / Profile combo box  │
//!   │ Diagnosis hint                                        │
//!   └───────────────────────────────────────────────────────┘

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GBox, Button, ComboBoxText, HeaderBar, Label,
    LevelBar, Orientation, Scale, Separator, Switch, Window,
};
use sonyctl_core::{diagnose, HeadsetSnapshot, ProfileKind};
use sonyctl_mdr::commands::{AncMode, NcasmState};

use super::equalizer::Equalizer;
use crate::bridge;
use crate::Control;
use crate::SnapshotRx;

/// Soft refresh period from glib's side. Underlying signal-driven updates
/// are always near-instant via `watch::Receiver::has_changed`; this only
/// bounds latency for the case where no signal arrived.
const POLL: Duration = Duration::from_millis(250);

pub fn build(app: &Application, mac: String, snap_rx: SnapshotRx, control: Control) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("sonyctl")
        .default_width(420)
        .default_height(0)
        .build();

    let header = HeaderBar::new();
    let title_label = Label::new(Some("sonyctl"));
    title_label.add_css_class("title");
    header.set_title_widget(Some(&title_label));
    window.set_titlebar(Some(&header));

    let outer = GBox::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    window.set_child(Some(&outer));

    // ── Status section ───────────────────────────────────────────────────
    let status_label = Label::builder()
        .label("Status")
        .halign(Align::Start)
        .css_classes(vec!["heading"])
        .build();
    outer.append(&status_label);

    let battery_row = GBox::builder().orientation(Orientation::Horizontal).spacing(8).build();
    let battery_caption = Label::builder().label("Battery").width_chars(12).halign(Align::Start).build();
    let battery_bar = LevelBar::builder()
        .min_value(0.0)
        .max_value(100.0)
        .hexpand(true)
        .build();
    let battery_text = Label::builder().label("—").halign(Align::End).width_chars(8).build();
    battery_row.append(&battery_caption);
    battery_row.append(&battery_bar);
    battery_row.append(&battery_text);
    outer.append(&battery_row);

    let conn_label = Label::builder().halign(Align::Start).build();
    outer.append(&conn_label);

    let profile_label = Label::builder().halign(Align::Start).build();
    outer.append(&profile_label);

    let codec_label = Label::builder().halign(Align::Start).build();
    outer.append(&codec_label);

    let diag_label = Label::builder()
        .halign(Align::Start)
        .css_classes(vec!["dim-label"])
        .wrap(true)
        .build();
    outer.append(&diag_label);

    outer.append(&Separator::new(Orientation::Horizontal));

    // ── Actions section ──────────────────────────────────────────────────
    let actions_label = Label::builder()
        .label("Actions")
        .halign(Align::Start)
        .css_classes(vec!["heading"])
        .build();
    outer.append(&actions_label);

    let action_row = GBox::builder().orientation(Orientation::Horizontal).spacing(8).build();
    let connect_btn = Button::with_label("Connect");
    let disconnect_btn = Button::with_label("Disconnect");
    disconnect_btn.add_css_class("destructive-action");
    action_row.append(&connect_btn);
    action_row.append(&disconnect_btn);
    outer.append(&action_row);

    let profile_row = GBox::builder().orientation(Orientation::Horizontal).spacing(8).build();
    let profile_caption = Label::builder().label("Profile").width_chars(12).halign(Align::Start).build();
    let profile_combo = ComboBoxText::builder().hexpand(true).build();
    profile_row.append(&profile_caption);
    profile_row.append(&profile_combo);
    outer.append(&profile_row);

    outer.append(&Separator::new(Orientation::Horizontal));

    // ── Sound mode (NCASM) ───────────────────────────────────────────────
    let ncasm_label = Label::builder()
        .label("Sound mode")
        .halign(Align::Start)
        .css_classes(vec!["heading"])
        .build();
    outer.append(&ncasm_label);

    let mode_row = GBox::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let mode_caption = Label::builder()
        .label("Mode")
        .width_chars(12)
        .halign(Align::Start)
        .build();
    let mode_combo = ComboBoxText::builder().hexpand(true).build();
    mode_combo.append(Some("off"), "Off");
    mode_combo.append(Some("nc"), "Noise Cancelling");
    mode_combo.append(Some("ambient"), "Ambient Sound");
    mode_row.append(&mode_caption);
    mode_row.append(&mode_combo);
    outer.append(&mode_row);

    let level_row = GBox::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let level_caption = Label::builder()
        .label("Ambient level")
        .width_chars(12)
        .halign(Align::Start)
        .build();
    let level_scale = Scale::with_range(Orientation::Horizontal, 1.0, 20.0, 1.0);
    level_scale.set_hexpand(true);
    level_scale.set_value(20.0);
    level_scale.set_round_digits(0);
    level_scale.set_draw_value(true);
    level_scale.set_value_pos(gtk4::PositionType::Right);
    level_scale.set_digits(0);
    level_row.append(&level_caption);
    level_row.append(&level_scale);
    outer.append(&level_row);

    let voice_row = GBox::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let voice_caption = Label::builder()
        .label("Voice passthrough")
        .hexpand(true)
        .halign(Align::Start)
        .build();
    let voice_switch = Switch::builder().halign(Align::End).build();
    voice_row.append(&voice_caption);
    voice_row.append(&voice_switch);
    outer.append(&voice_row);

    let auto_row = GBox::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let auto_caption = Label::builder()
        .label("Auto ambient")
        .hexpand(true)
        .halign(Align::Start)
        .build();
    let auto_switch = Switch::builder().halign(Align::End).build();
    auto_row.append(&auto_caption);
    auto_row.append(&auto_switch);
    outer.append(&auto_row);

    let equalizer = Equalizer::build(&outer, &control);

    let refresh_row = GBox::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .halign(Align::End)
        .build();
    let refresh_btn = Button::with_label("Refresh");
    refresh_row.append(&refresh_btn);
    outer.append(&refresh_row);

    // ── Wire up control buttons ──────────────────────────────────────────
    {
        let control = control.clone();
        connect_btn.connect_clicked(move |_| control.connect());
    }
    {
        let control = control.clone();
        disconnect_btn.connect_clicked(move |_| control.disconnect());
    }
    {
        let control = control.clone();
        refresh_btn.connect_clicked(move |_| control.refresh_sound());
    }

    // Suppress flag is shared by every widget that programmatically reflects
    // remote state, so user-driven signals can be told apart from snapshot-
    // driven updates.
    let suppress: Rc<Cell<bool>> = Default::default();

    {
        let control = control.clone();
        let suppress = suppress.clone();
        profile_combo.connect_changed(move |combo| {
            if suppress.get() {
                return;
            }
            if let Some(active_id) = combo.active_id() {
                control.set_profile(active_id.to_string());
            }
        });
    }

    let ncasm_widgets = NcasmWidgets {
        mode_combo: mode_combo.clone(),
        level_scale: level_scale.clone(),
        voice_switch: voice_switch.clone(),
        auto_switch: auto_switch.clone(),
    };

    // Slider drag fires `value-changed` continuously. Debounce so we send
    // one SET per "settling point" rather than per pixel of drag.
    let slider_pending: Rc<Cell<Option<glib::SourceId>>> = Default::default();
    {
        let control = control.clone();
        let suppress = suppress.clone();
        let widgets = ncasm_widgets.clone();
        let pending = slider_pending.clone();
        level_scale.connect_value_changed(move |_| {
            if suppress.get() {
                return;
            }
            if let Some(id) = pending.replace(None) {
                id.remove();
            }
            let control = control.clone();
            let widgets = widgets.clone();
            let pending_inner = pending.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(250), move || {
                pending_inner.set(None);
                if let Some(state) = widgets.snapshot() {
                    control.set_ncasm(state);
                }
            });
            pending.set(Some(id));
        });
    }

    {
        let control = control.clone();
        let suppress = suppress.clone();
        let widgets = ncasm_widgets.clone();
        mode_combo.connect_changed(move |_| {
            if suppress.get() {
                return;
            }
            if let Some(state) = widgets.snapshot() {
                control.set_ncasm(state);
            }
        });
    }

    for switch in [&voice_switch, &auto_switch] {
        let control = control.clone();
        let suppress = suppress.clone();
        let widgets = ncasm_widgets.clone();
        switch.connect_active_notify(move |_| {
            if suppress.get() {
                return;
            }
            if let Some(state) = widgets.snapshot() {
                control.set_ncasm(state);
            }
        });
    }

    // ── Pump snapshots into the UI ───────────────────────────────────────
    {
        let title_label = title_label.clone();
        let widgets = StatusWidgets {
            battery_bar: battery_bar.clone(),
            battery_text: battery_text.clone(),
            conn_label: conn_label.clone(),
            profile_label: profile_label.clone(),
            codec_label: codec_label.clone(),
            diag_label: diag_label.clone(),
            connect_btn: connect_btn.clone(),
            disconnect_btn: disconnect_btn.clone(),
        };
        let profile_combo = profile_combo.clone();
        let _mac = mac.clone();
        let suppress = suppress.clone();
        let ncasm_widgets_for_status = ncasm_widgets.clone();
        let equalizer = equalizer.clone();
        let refresh_btn_for_status = refresh_btn.clone();
        let control_for_status = control.clone();
        let last_connected: Rc<Cell<Option<bool>>> = Default::default();

        bridge::pump(snap_rx, POLL, move |snap| {
            title_label.set_text(snap.label());
            apply_status(snap, &widgets);
            apply_profiles(snap, &profile_combo, &suppress);

            let connected = snap.connected.unwrap_or(false);
            ncasm_widgets_for_status.set_sensitive(connected);
            equalizer.set_sensitive(connected);
            refresh_btn_for_status.set_sensitive(connected);

            // Auto-refresh sound state on the rising edge of `connected`.
            if last_connected.get() != Some(connected) {
                last_connected.set(Some(connected));
                if connected {
                    control_for_status.refresh_sound();
                }
            }
        });
    }

    {
        let widgets = ncasm_widgets.clone();
        let suppress = suppress.clone();
        bridge::pump(control.sound_rx.clone(), POLL, move |state| {
            if let Some(s) = state {
                widgets.apply(s.ncasm, &suppress);
                equalizer.apply(s.eq.as_ref());
            }
        });
    }

    Window::set_default_icon_name("audio-headset-bluetooth");
    window.present();
}

#[derive(Clone)]
struct NcasmWidgets {
    mode_combo: ComboBoxText,
    level_scale: Scale,
    voice_switch: Switch,
    auto_switch: Switch,
}

impl NcasmWidgets {
    /// Build an `NcasmState` from the current widget values. Returns
    /// `None` if the mode combo is not a recognized id (shouldn't happen
    /// in practice).
    fn snapshot(&self) -> Option<NcasmState> {
        let mode = match self.mode_combo.active_id().as_deref() {
            Some("off") => AncMode::Off,
            Some("nc") => AncMode::NoiseCancelling,
            Some("ambient") => AncMode::AmbientSound,
            _ => return None,
        };
        Some(NcasmState {
            mode,
            voice_passthrough: self.voice_switch.is_active(),
            ambient_level: self.level_scale.value().round() as u8,
            auto_ambient: self.auto_switch.is_active(),
        })
    }

    /// Reflect a remote-sourced state into the widgets without triggering
    /// the change handlers (which would loop the SET back to the device).
    fn apply(&self, s: NcasmState, suppress: &Rc<Cell<bool>>) {
        suppress.set(true);
        let id = match s.mode {
            AncMode::Off => "off",
            AncMode::NoiseCancelling => "nc",
            AncMode::AmbientSound => "ambient",
        };
        self.mode_combo.set_active_id(Some(id));
        self.level_scale.set_value(s.ambient_level as f64);
        self.voice_switch.set_active(s.voice_passthrough);
        self.auto_switch.set_active(s.auto_ambient);
        suppress.set(false);
    }

    fn set_sensitive(&self, on: bool) {
        self.mode_combo.set_sensitive(on);
        self.level_scale.set_sensitive(on);
        self.voice_switch.set_sensitive(on);
        self.auto_switch.set_sensitive(on);
    }
}

struct StatusWidgets {
    battery_bar: LevelBar,
    battery_text: Label,
    conn_label: Label,
    profile_label: Label,
    codec_label: Label,
    diag_label: Label,
    connect_btn: Button,
    disconnect_btn: Button,
}

fn apply_status(snap: &HeadsetSnapshot, w: &StatusWidgets) {
    let battery_bar = &w.battery_bar;
    let battery_text = &w.battery_text;
    let conn_label = &w.conn_label;
    let profile_label = &w.profile_label;
    let codec_label = &w.codec_label;
    let diag_label = &w.diag_label;
    let connect_btn = &w.connect_btn;
    let disconnect_btn = &w.disconnect_btn;
    match snap.battery.as_ref() {
        Some(b) => {
            battery_bar.set_value(b.percent as f64);
            battery_text.set_text(&format!("{} %", b.percent));
        }
        None => {
            battery_bar.set_value(0.0);
            battery_text.set_text("—");
        }
    }

    let connected = snap.connected.unwrap_or(false);
    conn_label.set_text(&format!(
        "Connection: {}",
        if connected { "connected" } else { "disconnected" }
    ));
    connect_btn.set_sensitive(!connected);
    disconnect_btn.set_sensitive(connected);

    profile_label.set_text(&format!(
        "Active profile: {}",
        snap.pipewire_profile.as_deref().unwrap_or("—")
    ));
    codec_label.set_text(&format!(
        "Codec: {}",
        snap.pipewire_codec.as_deref().unwrap_or("—")
    ));

    diag_label.set_text(&format!(
        "{:?} — {}",
        snap.battery_diagnosis,
        diagnose::hint(snap.battery_diagnosis)
    ));
}

fn apply_profiles(
    snap: &HeadsetSnapshot,
    combo: &ComboBoxText,
    suppress: &Rc<Cell<bool>>,
) {
    suppress.set(true);
    combo.remove_all();

    // Order: HFP variants first, then A2DP, then anything else, then off.
    let mut profiles = snap.available_profiles.clone();
    profiles.sort_by_key(|p| match p.kind {
        ProfileKind::HeadsetHeadUnit => 0,
        ProfileKind::A2dpSink => 1,
        ProfileKind::Other => 2,
        ProfileKind::Off => 3,
    });

    for p in &profiles {
        if !p.available {
            continue;
        }
        let label = if p.description.is_empty() {
            p.name.clone()
        } else {
            format!("{} — {}", p.name, p.description)
        };
        combo.append(Some(&p.name), &label);
    }

    if let Some(active) = snap.pipewire_profile.as_deref() {
        combo.set_active_id(Some(active));
    }
    suppress.set(false);
}
