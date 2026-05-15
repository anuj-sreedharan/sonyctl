# sonyctl — Architecture

> Greenfield Rust workspace for monitoring & controlling the Sony WH-1000XM6
> (and similar Bluetooth headsets) on Linux. Pop!_OS 22.04 / GNOME, with a
> path to Pop!_OS COSMIC later.

## Goals (in scope)

- Live battery, profile, codec, connection state — pulled from BlueZ + UPower
  + PipeWire over D-Bus.
- "Tier A" controls — connect/disconnect, A2DP↔HFP profile switch, codec
  selection — using only standard Linux audio APIs (no Sony reverse
  engineering).
- One CLI binary (`sonyctl`) and one desktop app binary (`sonyctl-app`),
  sharing a single core library.
- D-Bus event-driven (no polling) where supported by the underlying API.

## Non-goals (deliberately deferred)

- "Tier B" Sony controls (ANC mode, ambient sound level, EQ, multipoint,
  button mapping). These require reverse-engineering the Sony control
  protocol on the WH-1000XM6 SDP UUIDs. Tracked as a separate spike.
- Cross-distro support beyond systemd + PipeWire + BlueZ-experimental.
- Multiple devices managed concurrently. The CLI/app are scoped to one MAC.
- `libadwaita` widgets — the host system has libadwaita 1.1 which is older
  than what current `libadwaita-rs` releases target. Plain `gtk4-rs` is used.
  Re-introducing libadwaita is a single dependency upgrade away once the
  baseline GNOME version moves.
- An automated test suite. The MVP relies on `cargo check` + manual probing
  against the live BlueZ stack. Test traits + fakes are hooks left in the
  design; populating them is Phase 2.

## Workspace layout

```
sonyctl/
├── Cargo.toml                         (workspace)
├── README.md
├── docs/
│   └── ARCHITECTURE.md                (this file)
└── crates/
    ├── sonyctl-core/                  (library — no UI, no toolkit)
    │   ├── Cargo.toml
    │   └── src/
    │       ├── lib.rs                 (re-exports)
    │       ├── error.rs               (thiserror Error)
    │       ├── model.rs               (snapshot types)
    │       ├── diagnose.rs            (BatteryDiagnosis derivation)
    │       ├── bluez/
    │       │   ├── mod.rs             (BluezClient)
    │       │   ├── proxies.rs         (#[zbus::proxy] traits)
    │       │   ├── device.rs          (Device1 read/write)
    │       │   ├── battery.rs         (Battery1 read)
    │       │   └── adapter.rs         (Adapter1 + ExperimentalFeatures)
    │       ├── upower.rs              (UPower D-Bus client)
    │       ├── audio/
    │       │   ├── mod.rs
    │       │   ├── pipewire.rs        (pw-dump parsing)
    │       │   └── profile.rs         (pactl set-card-profile)
    │       └── state.rs               (Watcher: events → snapshot stream)
    │
    ├── sonyctl-cli/                   (binary: `sonyctl`)
    │   ├── Cargo.toml
    │   └── src/
    │       ├── main.rs                (clap dispatch)
    │       ├── cmd/
    │       │   ├── probe.rs
    │       │   ├── watch.rs
    │       │   ├── list.rs
    │       │   ├── explain.rs
    │       │   ├── connect.rs
    │       │   ├── disconnect.rs
    │       │   └── set_profile.rs
    │       └── render.rs              (human + json output)
    │
    └── sonyctl-app/                   (binary: `sonyctl-app`)
        ├── Cargo.toml
        └── src/
            ├── main.rs                (gtk + tokio bootstrap)
            ├── bridge.rs              (tokio runtime ↔ glib bridge)
            ├── ui/
            │   ├── mod.rs
            │   ├── window.rs          (ApplicationWindow + content)
            │   └── icons.rs           (battery glyph picker)
            └── tray.rs                (ksni StatusNotifierItem)
```

## Layering

```
┌──────────────────────────────────────────────┐
│           sonyctl-cli   sonyctl-app          │  binaries
└────────────────┬───────────────┬─────────────┘
                 │               │
                 ▼               ▼
        ┌──────────────────────────────┐
        │       sonyctl-core           │  library
        │ ┌──────────────────────────┐ │
        │ │ state::Watcher (orches.) │ │
        │ ├──────────────────────────┤ │
        │ │ bluez │ upower │ audio   │ │
        │ ├──────────────────────────┤ │
        │ │     model + diagnose     │ │
        │ └──────────────────────────┘ │
        └─┬────────┬──────────────┬────┘
          │        │              │
          ▼        ▼              ▼
       BlueZ   UPower      PipeWire (subprocess)
       D-Bus   D-Bus       (pw-dump / pactl)
```

Strict rules:
- `sonyctl-core` does not depend on any UI toolkit.
- Backends do not depend on each other; only `state::Watcher` composes them.
- All public types in `model` derive `Debug + Clone + Serialize`.
- Backend errors are absorbed into the snapshot (`HeadsetSnapshot::errors`)
  rather than propagated, so a failing UPower never breaks BlueZ.

## Concurrency model

Single tokio runtime. The BlueZ client speaks `zbus 5` (tokio-native).

`state::Watcher::run()` returns immediately and spawns:
- One task per long-lived signal subscription (Device1 props, adapter props,
  ObjectManager InterfacesAdded/Removed).
- A coordinator task that on any incoming signal calls `Watcher::snapshot()`
  and pushes the result into a `tokio::sync::watch::Sender<HeadsetSnapshot>`.

Consumers (CLI watch, GUI) hold a `watch::Receiver<HeadsetSnapshot>` and
either:
- Poll synchronously: `rx.borrow_and_update().clone()`
- React to changes: `while rx.changed().await.is_ok() { … }`

The GUI process runs *two* event loops — tokio (D-Bus + state) on a worker
thread, glib (GTK4) on the main thread. They are bridged in `bridge.rs` via
`async-channel` for command/event traffic.

## State machine summary

```
                    ┌──────────────┐
                    │  Initialize  │
                    └──────┬───────┘
                           │ connect to system bus
                           ▼
            ┌──────────────────────────────┐
            │  Subscribe signals + snapshot│◄────────┐
            └──────┬───────────────────────┘         │
                   │ initial fanout                  │
                   ▼                                 │
            ┌─────────────┐                          │ on signal
            │   Steady    │ ──── poll N s ────► resnap
            └─────┬───────┘                          │
                  │ Connected = false                │
                  ▼                                  │
            ┌─────────────┐                          │
            │ Disconnected│ ───────── on             │
            └─────┬───────┘    InterfacesAdded ──────┘
                  │ exit signal
                  ▼
            ┌─────────────┐
            │  Shutdown   │
            └─────────────┘
```

The "Disconnected" state is *not* an error — it's a steady state. A common
flow is: bluetoothd restart → device temporarily missing from the
ObjectManager → reappears after `bluetoothctl connect` → battery republished
once the headset emits an HFP `+IPHONEACCEV` / `+BIEV`.

## Diagnosis layer

`BatteryDiagnosis` is computed last, in `diagnose.rs`. The order matters: the
most actionable cause must be reported first.

```text
1. Available                                  ← battery is published
2. DeviceDisconnected                         ← obvious: connect headset
3. BatteryProviderAvailableButNoProviderObject← bluetoothd needs --experimental
4. CurrentProfileIsA2dpOnly                   ← switch to HFP at least once
5. BlueZBattery1Missing (HFP-capable device)  ← XAPL/+BIEV likely missing
6. GattBatteryServiceMissing (LE-only device) ← out of scope for XM6
7. UnsupportedByCurrentLinuxStack             ← give up gracefully
8. Unknown                                    ← no rule matched
```

This diagnosis is the *user-visible* output of the app when battery is not
available — the popup window's "Status" section says exactly which step is
missing, with a one-line fix hint.

## Control surface (Tier A only)

Three operations, all exposed in both the CLI and the GUI:

| Operation | Mechanism | Re-enters which path? |
|---|---|---|
| Connect / Disconnect | `org.bluez.Device1.{Connect,Disconnect}` | BlueZ |
| Switch A2DP ↔ HFP | `pactl set-card-profile bluez_card.<MAC> <profile>` | PipeWire |
| Pick A2DP codec | same — each codec is a distinct PipeWire profile | PipeWire |

Volume/mute is intentionally NOT in scope — it's already covered by every
GNOME volume widget. We don't replicate it.

## Errors and logging

- Public errors in `sonyctl-core::error::Error` (thiserror enum). These leak
  out only when the operation cannot be completed at all (no bus connection,
  invalid MAC). Backend-level transient failures are stashed on the snapshot.
- `tracing` everywhere, with `tracing-subscriber` env-filter at binary
  entry-points.
- Default log level for the GUI: `warn,sonyctl_core=info,sonyctl_app=info`.

## Packaging path (informational, not part of MVP)

- Flatpak (preferred for GUI). `org.gnome.Platform//47` runtime; permission
  for D-Bus access to `org.bluez`, `org.freedesktop.UPower`, and the user
  PipeWire bus; `--talk-name=org.kde.StatusNotifierWatcher` for the tray.
- `cargo deb` for a `.deb` for users who don't want Flatpak.
- The CLI is small enough to ship as a static-friendly binary.

## Known constraints

- BlueZ `--experimental` is a host-side prerequisite for `Battery1`. Out of
  scope to automate; the GUI's diagnosis layer points at it explicitly.
- `WirePlumber` gives up retrying battery-provider registration after a
  single `UnknownMethod` failure. The app reports this state but cannot fix
  it without restarting the user service. A future iteration could offer to
  trigger `systemctl --user restart wireplumber`.
- PipeWire stream auto-switching can fight a manual profile switch when an
  application is actively streaming to the bluez sink. The control layer
  detects this (post-switch state mismatch) and surfaces a hint.
