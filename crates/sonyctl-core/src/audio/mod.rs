//! Audio-side enrichment & control.
//!
//! Reads via `pw-dump` (PipeWire) and writes via `pactl` (Pulse compatibility
//! layer of pipewire-pulse). We deliberately avoid speaking the PipeWire
//! native protocol — `pw-dump` + `pactl` are stable enough and avoid the
//! large `pipewire-rs` dependency for an MVP.

pub mod pipewire;
pub mod profile;

pub use pipewire::PipewireProbe;
pub use profile::{set_card_profile, CARD_PREFIX};
