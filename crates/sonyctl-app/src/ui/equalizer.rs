//! Equalizer section: preset picker and one slider per band. Bands are only
//! editable on custom presets. Hidden until the headset reports an equalizer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{Align, Box as GBox, ComboBoxText, Label, Orientation, Scale, Separator};
use sonyctl_mdr::eq::{EqCapability, EqPreset, EqState};

use crate::Control;

#[derive(Clone)]
pub struct Equalizer {
    section: GBox,
    preset_combo: ComboBoxText,
    band_row: GBox,
    inner: Rc<Inner>,
}

struct Inner {
    control: Control,
    scales: RefCell<Vec<Scale>>,
    capability: RefCell<Option<EqCapability>>,
    /// The preset the sliders currently show.
    preset: Cell<Option<EqPreset>>,
    /// Set while widgets are updated from headset state.
    suppress: Cell<bool>,
    /// Debounce timer for a slider change that has not been sent yet.
    pending: RefCell<Option<glib::SourceId>>,
}

impl Equalizer {
    pub fn build(parent: &GBox, control: &Control) -> Self {
        let section = GBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .visible(false)
            .build();
        section.append(&Separator::new(Orientation::Horizontal));
        let heading = Label::builder()
            .label("Equalizer")
            .halign(Align::Start)
            .css_classes(vec!["heading"])
            .build();
        section.append(&heading);
        let preset_combo = ComboBoxText::builder().hexpand(true).build();
        section.append(&preset_combo);
        let band_row = GBox::builder()
            .orientation(Orientation::Horizontal)
            .homogeneous(true)
            .build();
        section.append(&band_row);
        parent.append(&section);

        let inner = Rc::new(Inner {
            control: control.clone(),
            scales: RefCell::default(),
            capability: RefCell::default(),
            preset: Cell::default(),
            suppress: Cell::default(),
            pending: RefCell::default(),
        });
        {
            let inner = inner.clone();
            preset_combo.connect_changed(move |combo| {
                if inner.suppress.get() {
                    return;
                }
                if let Some(id) = combo.active_id().and_then(|id| id.parse().ok()) {
                    // Drop an unsent band edit rather than reselect its preset.
                    if let Some(pending) = inner.pending.take() {
                        pending.remove();
                    }
                    inner.control.select_eq_preset(EqPreset(id));
                }
            });
        }
        Self {
            section,
            preset_combo,
            band_row,
            inner,
        }
    }

    pub fn set_sensitive(&self, on: bool) {
        self.section.set_sensitive(on);
    }

    /// Reflect headset state without sending it back.
    pub fn apply(&self, eq: Option<&(EqCapability, EqState)>) {
        self.section.set_visible(eq.is_some());
        let Some((capability, state)) = eq else {
            return;
        };
        if self.inner.pending.borrow().is_some() {
            return;
        }
        self.inner.suppress.set(true);
        if self.inner.capability.borrow().as_ref() != Some(capability) {
            self.rebuild(capability);
        }
        self.preset_combo
            .set_active_id(Some(&state.preset.0.to_string()));
        self.inner.preset.set(Some(state.preset));
        for (scale, band) in self.inner.scales.borrow().iter().zip(&state.bands) {
            scale.set_value(f64::from(*band));
        }
        self.band_row.set_sensitive(state.preset.is_custom());
        self.inner.suppress.set(false);
    }

    fn rebuild(&self, capability: &EqCapability) {
        self.preset_combo.remove_all();
        for preset in &capability.presets {
            self.preset_combo
                .append(Some(&preset.0.to_string()), &preset.to_string());
        }
        while let Some(child) = self.band_row.first_child() {
            self.band_row.remove(&child);
        }
        let limit = f64::from(capability.limit);
        let mut scales = Vec::new();
        for hz in &capability.frequencies {
            let scale = Scale::with_range(Orientation::Vertical, -limit, limit, 1.0);
            scale.set_inverted(true);
            scale.set_round_digits(0);
            scale.set_digits(0);
            scale.set_draw_value(true);
            scale.set_height_request(140);
            scale.set_tooltip_text(Some(&format!("{hz} Hz")));
            let inner = self.inner.clone();
            scale.connect_value_changed(move |_| Inner::band_changed(&inner));

            let column = GBox::new(Orientation::Vertical, 4);
            column.append(&scale);
            let name = if *hz >= 1000 {
                format!("{}k", f64::from(*hz) / 1000.0)
            } else {
                hz.to_string()
            };
            column.append(&Label::new(Some(&name)));
            self.band_row.append(&column);
            scales.push(scale);
        }
        self.inner.scales.replace(scales);
        self.inner.capability.replace(Some(capability.clone()));
    }
}

impl Inner {
    /// Send the bands once the slider settles.
    fn band_changed(this: &Rc<Self>) {
        if this.suppress.get() {
            return;
        }
        if let Some(pending) = this.pending.take() {
            pending.remove();
        }
        let inner = this.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(250), move || {
            inner.pending.replace(None);
            if let Some(preset) = inner.preset.get() {
                let scales = inner.scales.borrow();
                let bands = scales.iter().map(|s| s.value().round() as i8).collect();
                inner.control.set_eq_bands(preset, bands);
            }
        });
        this.pending.replace(Some(id));
    }
}
