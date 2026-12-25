//! Sony MDR / "Headphones Connect" RFCOMM protocol — research crate.
//!
//! This crate is **not** a stable API. It implements (and probes) the framing
//! used by the official Sony Sound Connect (formerly Headphones Connect)
//! mobile app to control noise cancelling, ambient sound, EQ, multipoint, etc.
//!
//! Public references:
//! - Sony Headphones Bluetooth Documentation (community reverse-engineering)
//!   <https://ohm-app.github.io/sony-headphones-bluetooth-documentation/>
//! - `Plutoberth/SonyHeadphonesClient`, `mos9527/SonyHeadphonesClient`.
//!
//! WH-1000XM6 was *not* in any public RE project as of mid-2026, so this is
//! a discovery effort. The framing is XM3/XM4/XM5-derived; whether it
//! survives unchanged on XM6 is exactly what `bin/mdr_probe.rs` answers.

pub mod autoeq;
pub mod commands;
pub mod dsee;
pub mod eq;
pub mod frame;
pub mod multipoint;
pub mod rfcomm;
pub mod sidetone;
