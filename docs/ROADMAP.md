# Roadmap

> Larger pieces of future work that are deliberately NOT in flight.
> Smaller deferrals (single decisions, "revisit when X happens") live in
> `SESSION_HANDOFF.md` §10.

---

## 1. Tauri UI migration

**Goal.** Replace the GTK4 frontend with a Tauri shell + HTML/CSS/JS UI.
Motivation: smoother animations than GTK affords without major work,
modern frontend tooling, foundation for cross-platform packaging.

**Scope.**
- New crate `sonyctl-tauri` (binary) alongside the existing `sonyctl-app`.
  Both can coexist while the new UI is being built.
- Tauri commands wrapping the methods on `Control` today
  (`refresh_ncasm`, `set_ncasm`, `connect`, `disconnect`, `set_profile`).
- Tauri events emitted from the existing `watch::Receiver`s, replacing
  the `bridge::pump` GTK glue.
- Frontend in Svelte (preferred for animation ergonomics via Motion One)
  or React; not yet decided.
- Once at parity, retire `sonyctl-app` and rename `sonyctl-tauri` →
  `sonyctl-app`.

**What stays untouched.** `sonyctl-core` (BlueZ + UPower + PipeWire) and
`sonyctl-mdr` (Sony protocol). Both are pure-Rust libraries already and
the IPC layer wraps them without modification.

**Dependencies / open questions.**
- Frontend framework choice (lock before scaffolding the project).
- Whether to keep the ksni system tray or move tray ownership into the
  Tauri runtime (`tauri-plugin-system-tray` works on Linux but the
  experience varies across DEs).
- Packaging: AppImage vs Flatpak vs `.deb`. Tauri's bundler ships all
  three but each has gotchas on Pop!_OS.

**Rough effort.** 1–2 weekends for parity with the current GTK app.

**Not in scope here.** Cross-platform Bluetooth shims (macOS / Windows
transports). Tauri solves the UI layer only; the system access work is
tracked separately if/when we go cross-platform — see `ARCHITECTURE.md`
"Cross-platform" notes (TODO: add) and the `Watcher` / `RfcommTransport`
trait sketches that would precede that work.

---

## 2. Marshall Motif ANC II Plus support

**Goal.** Bring the same level of control we have for the Sony WH-1000XM6
to the Marshall Motif ANC II Plus: ANC mode, transparency, EQ presets,
and whatever else the Marshall Bluetooth app exposes.

**Why this is more than a small extension.** The current crate is named
`sonyctl-mdr` because the protocol it speaks (`SOF | data_type | seq |
length | payload | checksum | EOF`, opcode tables, NCASM sub-opcodes)
is *Sony's* MDR protocol. Marshall headphones do not speak MDR. Their
control channel is almost certainly either a custom RFCOMM frame format
or — more likely on modern Marshall hardware — a vendor BLE GATT
service. Either way, treat this as a fresh reverse-engineering effort,
not a port.

**Workstreams.**
1. **Discover the control channel.** SDP dump (RFCOMM channels and
   UUIDs) plus a GATT enumeration for any Marshall-vendor services. The
   `mdr-probe` binary can be reused as-is for the SDP/RFCOMM side; for
   GATT we'd need a small new probe (likely via `bluer` since raw
   GATT-over-L2CAP is more involved than raw RFCOMM).
2. **Capture the official app.** Same procedure as we did for Sony —
   Android btsnoop log of the Marshall app while toggling each control,
   then decode with `mdr-decode-snoop` (the BTsnoop / ACL / L2CAP layer
   is vendor-agnostic; only the framing on top is Sony-specific). For
   GATT-backed control, the relevant frames are L2CAP CID 0x0004
   (ATT) Write Request / Notify on Marshall's vendor characteristics.
3. **Design a vendor abstraction.** Introduce a `HeadphoneControl`
   trait in a new `sonyctl-control` (or rename the workspace —
   "headctl"?) crate, with `SonyMdr` and `MarshallMotif` impls. Move
   the typed methods (`set_ncasm`, etc.) up to vendor-specific
   sub-traits since they don't share semantics across vendors.
4. **UI.** The GTK or Tauri app picks the impl based on the device's
   advertised vendor in BlueZ (Manufacturer or Modalias). The existing
   "Sound mode" UI group is Sony-shaped today; a Marshall device may
   have different fields (e.g. M-Mode + transparency level + mic mode).

**Dependencies / open questions.**
- Hardware. We need a paired Marshall Motif ANC II Plus to do the
  capture and the live testing.
- BLE vs RFCOMM. If GATT-only, the `RfcommStream` in `sonyctl-mdr` is
  not reusable; we'd add a `GattClient` (likely backed by `bluer`).
- Naming. If the project grows to multi-vendor, `sonyctl` is a
  misnomer. Decide on rename before writing too many crate-level docs.

**Rough effort.** Hard to bound until we see what the Marshall app does.
Comparable Sony work took ~1 day of capture + decode for the ANC piece
specifically; full feature parity (EQ, multipoint, etc.) would be
weeks. Marshall could be similar or much harder depending on whether
they ship plaintext frames or use any obfuscation.

**Out of scope here.** Other Marshall models (Major V, Monitor III,
etc.) — the Motif ANC II Plus is the named target; sibling models
likely share the protocol but verification belongs in a follow-up.

---

## Conventions for adding to this file

Keep entries here when **all three** are true:
- The work is meaningfully larger than a one-session change.
- It has a clear motivation that isn't "would be nice to have".
- It has identifiable dependencies / open questions worth writing down
  before the work starts.

Anything smaller — single deferred decisions, "revisit when X" notes —
goes in `SESSION_HANDOFF.md` §10 instead.
