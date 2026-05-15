# Session Handoff — Sony WH-1000XM6 / sonyctl

> Last updated: 2026-05-02.
>
> Read this first when resuming. Everything else (`ARCHITECTURE.md`,
> `MDR_PROBE_*.md`, `WH1000XM6_LINUX_BATTERY_INVESTIGATION.md`) is detail
> reference; this file is the entry-point.

---

## 1. 30-second status

The project has two halves, both checked in locally (no upstream):

1. **`~/dev/sonyctl`** — the *active* project. A Rust workspace
   that watches and controls the headset on Pop!_OS / GNOME end-to-end:
   battery + connection + profile (Tier A) **and** ANC / Ambient Sound /
   voice passthrough / ambient level / auto-ambient (Tier B, decoded
   from a btsnoop capture on 2026-05-02).
2. **`~/dev/bluetooth`** — the original *investigation* repo
   from earlier in the session. Diagnostic scripts, raw dumps, and the
   first Rust scaffold (`sony-bt-monitor/`). Useful as a reference.
   `sonyctl` supersedes it.

Bottom line: battery monitoring + Tier-A control + Tier-B ANC control
are all working end-to-end on this host. The GUI's "Sound mode" group
(mode dropdown, ambient slider, voice/auto switches) drives the headset
live; remaining work is polish (notify-driven UI updates, EQ, multipoint).

---

## 2. Host configuration that *must* persist

These are state changes made to the host during the session. If anything
seems broken when you resume, check these first.

### bluetoothd `--experimental` drop-in

`/etc/systemd/system/bluetooth.service.d/override.conf`:

```ini
[Service]
ExecStart=
ExecStart=/usr/lib/bluetooth/bluetoothd --experimental
```

Without this, `org.bluez.BatteryProviderManager1` is not exposed and
WirePlumber refuses to publish battery readings. Verify with:

```bash
ps -eo pid,cmd | grep '[b]luetoothd'
# Expect: /usr/lib/bluetooth/bluetoothd --experimental
busctl introspect org.bluez /org/bluez/hci0 | grep BatteryProviderManager1
# Expect: a method line
```

If that disappears (e.g. after a `bluetooth.service` reset by a
package upgrade), reapply via `sudo systemctl edit bluetooth.service`.

### Apt packages installed during this session

```text
libgtk-4-dev          # for sonyctl-app build
libadwaita-1-dev      # currently unused — kept for future libadwaita upgrade
libdbus-1-dev         # for sonyctl-app's ksni dependency (libdbus-sys)
```

---

## 3. Headset

| field | value |
|---|---|
| Model | Sony WH-1000XM6 |
| MAC | `AA:BB:CC:DD:EE:FF` |
| BlueZ object path | `/org/bluez/hci0/dev_80_99_E7_F9_DD_CF` |
| pactl/PipeWire card | `bluez_card.80_99_E7_F9_DD_CF` |
| MDR catalogue ID | `MDRID298400` (from `GET_DEVICE_INFO`) |
| Internal product code | `HP002` |
| Sony control RFCOMM channel | **9** (UUID `956c7b26-d49a-4ba8-b03f-b17d393cb6e2`) |

The headset goes to sleep aggressively. If `bluetoothctl connect` says
`Host is down`, the headset is off — power-cycle it from the device
itself. ACL re-establishment takes ~5 s; the `Battery1` interface
republishes ~5–8 s after Connected goes true (faster if you flip the
profile to HFP at least once).

---

## 4. Repository layout

### `~/dev/sonyctl` (the workspace)

```
sonyctl/                       # git: master, no upstream
├── Cargo.toml                 # workspace
├── README.md
├── docs/
│   ├── ARCHITECTURE.md        # design rationale + state machine
│   ├── DESKTOP_APP_RESEARCH.md   # research that led to the GTK choice
│   ├── MDR_PROBE_NOTES.md     # Sony protocol RE notes + Android plan
│   ├── MDR_PROBE_RESULTS.md   # what was discovered live on this XM6
│   └── SESSION_HANDOFF.md     # ← you are here
└── crates/
    ├── sonyctl-core/          # zbus + UPower + PipeWire + diagnose
    ├── sonyctl-cli/           # `sonyctl` binary
    ├── sonyctl-app/           # `sonyctl-app` binary (GTK4 + ksni tray)
    └── sonyctl-mdr/           # research: MDR frame codec + 3 probe binaries
```

Git history (4 commits, all local):

```
baf1582  Discover MDR command set on WH-1000XM6
f71fd02  sonyctl-mdr: research crate + RFCOMM channel probe
c7dfa57  Clippy cleanup: factor ManagedObjects type, bundle window widgets
6aa4aad  Initial sonyctl workspace
```

### `~/dev/bluetooth` (predecessor; reference only)

```
bluetooth/
├── scripts/
│   ├── investigate_wh1000xm6.sh          # read-only diagnostics dump
│   ├── test_wh1000xm6_profiles.sh        # active profile-sweep
│   └── btmon_capture.md                  # btmon procedure
├── docs/
│   ├── WH1000XM6_LINUX_BATTERY_INVESTIGATION.md   # original RE doc
│   └── RUST_DESIGN.md                    # superseded by sonyctl docs
├── diagnostics/wh1000xm6/<timestamp>/    # raw captures (kept for reference)
├── FINAL_SUMMARY.md
└── sony-bt-monitor/                      # earlier Rust scaffold (superseded)
```

Use this folder for the original diagnostic data; do new work in `sonyctl/`.

---

## 5. What works today (known-good)

Run from `~/dev/sonyctl`:

```bash
# 1. Build everything (release).
cargo build --release

# 2. CLI — should report 78% (or current battery) when headset is on:
./target/release/sonyctl probe --mac AA:BB:CC:DD:EE:FF

# 3. CLI subcommands:
./target/release/sonyctl list
./target/release/sonyctl explain --mac AA:BB:CC:DD:EE:FF
./target/release/sonyctl set-profile --mac AA:BB:CC:DD:EE:FF headset-head-unit-msbc
./target/release/sonyctl connect --mac AA:BB:CC:DD:EE:FF
./target/release/sonyctl disconnect --mac AA:BB:CC:DD:EE:FF

# 4. GUI — opens a window with battery bar, profile dropdown, connect/disconnect:
./target/release/sonyctl-app --mac AA:BB:CC:DD:EE:FF
./target/release/sonyctl-app --mac AA:BB:CC:DD:EE:FF --no-tray   # without ksni

# 5. Tests — 6 + 5 unit tests, no live device required:
cargo test --workspace

# 6. Lint — should be silent:
cargo clippy --workspace --all-targets
```

Verified state at handoff:

- `cargo clippy --workspace --all-targets`: zero warnings.
- `cargo test --workspace`: **11/11** pass (6 in `sonyctl-core::diagnose`, 5 in `sonyctl-mdr::frame` + `rfcomm`).
- Release binaries: `sonyctl` ≈ 3.8 MB, `sonyctl-app` ≈ 4.5 MB, `mdr-probe` / `mdr-handshake` / `mdr-send` ≈ 0.5 MB each.
- End-to-end probe against the live headset returns battery via BlueZ Battery1 path with `source = BlueZBattery1`.

---

## 6. Architecture cheatsheet

Detail in `docs/ARCHITECTURE.md`; below is just enough to navigate.

```
┌─ binaries ──────────────────────────────────────────────┐
│  sonyctl (cli)        sonyctl-app (gtk4 + ksni)         │
└────────────────┬───────────────┬────────────────────────┘
                 ▼               ▼
       ┌────────────────────────────────┐
       │  sonyctl-core::Watcher         │
       │  ┌────────┬────────┬────────┐  │
       │  │ bluez  │ upower │ audio  │  │
       │  └────┬───┴────┬───┴────┬───┘  │
       │       │        │        │      │
       │       ▼        ▼        ▼      │
       │     model + diagnose layer     │
       └────────────────────────────────┘

┌─ research (NOT in the watch path) ──────────────────────┐
│  sonyctl-mdr                                             │
│   frame.rs  rfcomm.rs                                    │
│   bin/mdr_probe   mdr_handshake   mdr_send               │
└──────────────────────────────────────────────────────────┘
```

Key design decisions and the why:

- **Plain GTK4, no libadwaita.** Pop!_OS 22.04 has libadwaita 1.1.7;
  current `libadwaita-rs` targets 1.5+. Adding libadwaita = upgrading
  the whole desktop stack. Plain GTK4 looks fine on GNOME via Adwaita
  CSS. Re-evaluate when migrating to Pop!_OS COSMIC.
- **No `bluer` crate.** RFCOMM probing only needs four syscalls; pulling
  in `bluer` would balloon build time without buying us anything. Raw
  AF_BLUETOOTH socket lives in `sonyctl-mdr/src/rfcomm.rs`.
- **`pw-dump` subprocess for PipeWire** rather than `pipewire-rs`.
  The probe is read-only and stable. We can switch later if we add
  features that need streaming.
- **Tier A vs Tier B.** Tier A = standard Linux audio APIs (BlueZ,
  PipeWire) — implemented. Tier B = Sony proprietary (ANC etc.) —
  research crate only. The `sonyctl-app` UI shows a placeholder for
  Tier B that will be replaced once `sonyctl-mdr` exposes safe
  `set_anc_mode` / `get_*` APIs.

Single tokio runtime + single GTK glib main loop, bridged by
`tokio::sync::watch` polled from `glib::timeout_add_local` in
`sonyctl-app/src/bridge.rs`.

---

## 7. MDR protocol — what we know about WH-1000XM6 specifically

Detail in `docs/MDR_PROBE_RESULTS.md`. Critical facts:

- **Control RFCOMM channel: 9** (UUID `956c7b26-d49a-4ba8-b03f-b17d393cb6e2`).
- **Wire framing: identical to XM3/XM4/XM5** —
  `SOF 0x3e | data_type | seq | length(u32 BE) | payload | checksum | EOF 0x3c`.
  Bytes equal to `0x3c/0x3d/0x3e` in the checksum-covered region are
  escaped as `0x3d, byte ^ 0x10`. Checksum = sum-mod-256 of (data_type,
  seq, length-bytes, payload).
- **Sequence gotcha (cost us ~30 minutes):** the first command after
  the INIT exchange must be sent with `seq=1`. Frames sent with the
  wrong seq are silently dropped — no error, no ACK. `mdr-send --seq 0x01`
  is the canonical fix.
- **`data_type=0x0c`** (DATA_MDR / COMMAND_1) is the active command type.
  `0x0d` and `0x0e` are accepted syntactically but produce no observed
  reply on this device.
- The headset re-sends data responses 3× (likely loss-tolerance for
  RFCOMM); the listener loops in `mdr-handshake`/`mdr-send` deduplicate.

### Confirmed GET opcodes (request `[CMD, 0x02]`, response `[CMD+1, 0x02, ...]`)

| GET | Resp | Decoded payload | What it is |
|---:|---:|---|---|
| `0x06` | `0x07` | 44-pair manifest | **GET_CAPABILITIES** |
| `0x12` | `0x13` | `10` | unknown byte |
| `0x22` | `0x23` | `00 00` | unknown flag |
| `0x30` | `0x31` | `03 00 01 00` | unknown counter |
| `0x36` | `0x37` | length-prefixed strings: `HP002`, `MDRID298400`, `CE7`, serial `0000000005094931`, hash `7E656CE196F7FBD3` | **GET_DEVICE_INFO** |
| `0xb0` | `0xb1` | `cd 71` | unknown |
| `0xd2` | `0xd3` | `01` | unknown bool |
| `0xe2` | `0xe3` | `00 00` | unknown |
| `0xf0` | `0xf1` | `01 05 0f 1e` | **GET_AUTO_POWER_OFF_OPTIONS** ([1, 5, 15, 30] minutes) |

### Capability manifest (44 entries)

```
10 ff   12 ff   13 ff   14 ff   15 ff   16 ff   17 ff   23 ff
25 38   27 ff   20 ff   57 13   6d 0b   71 02   90 ff   a1 14
c1 ff   c2 ff   e2 1d   f1 3a   fc 0d   69 2c   f9 43   d1 3d
d3 2b   94 ff   41 31   42 3c   44 ff   ff 2f   d2 22   19 ff
eb 10   e5 11   e6 0e   e7 1c   fd 2d   b6 19   b0 44   b2 45
b8 21   b7 17   34 41   f4 25
```

Each pair is `(response_opcode, parameter_kind)`. The presence of
`(0x69, 0x2c)` confirms NCASM (ANC) support; `0x69` is the response/
notification opcode (per Plutoberth's `Constants.h`,
`NCASM_SET_PARAM = 0x68`, so `0x69` is the matching reply). Parameter
kind `0x2c` is a Sony tag we have not yet mapped.

### What is NOT yet known

- The exact GET request byte for NCASM. Tried `0x66`, `0x67`, `0x6a`,
  `0x6c` — all silent (ACK only, no data).
- The SET payload format on XM6. XM3/4 uses
  `[0x68, 0x02, mode_id, nc_on, ambient_level, focus_on_voice]`. XM6
  may have grown extra fields (wind reduction, voice-pickup focus mode).
- The notification subscription handshake for live ANC-state push.

### Things we deliberately did NOT try (and why)

- Sending `0x68` (SET) blind. Risk: undefined ANC state until next
  reboot.
- Fuzzing arbitrary opcodes. Risk: hitting reserved factory-test ranges.
- Writes to other Sony RFCOMM channels (the ten besides 9 in the SDP).
  Some of them likely require iAP authentication; failing that may
  trigger session-level blocking.

---

## 8. Single concrete next step that unblocks everything

**Capture the Sony Sound Connect Android app over Bluetooth HCI snoop.**

Procedure is in `docs/MDR_PROBE_NOTES.md §"Plan B: Android Bluetooth HCI
snoop"` — short version:

1. On the Android phone, enable Developer Options → "Bluetooth HCI snoop log".
2. Toggle Bluetooth off/on, connect the XM6 to the phone.
3. Open Sony Sound Connect, toggle each ANC mode (Off → NC → Ambient
   → Wind reduction). Wait 3 s between toggles.
4. Move the ambient slider end-to-end. Toggle Speak-to-Chat.
5. Force-stop Bluetooth to flush the snoop buffer.
6. `adb bugreport bluetooth-bugreport.zip`, then unzip and find
   `btsnoop_hci.log`.
7. Open in Wireshark. Filter on `bthci_acl`. Look for RFCOMM frames whose
   payload starts with `3e` — those are MDR frames that
   `sonyctl_mdr::frame::Frame::decode` can already parse correctly.

Once we have those bytes, the SET payload format is essentially given —
typically `[0x68, 0x02, mode_id, …]` matching what's in the XM3/4 docs
plus any new fields. Encoding a `set_anc_mode(mode: AncMode)` API in
`sonyctl-mdr` then becomes ~50 lines of Rust.

---

## 9. Where to plug Tier B once it's decoded

`crates/sonyctl-mdr/src/`:

- Add `commands.rs` with `pub fn get_anc_state() -> AncState` and
  `pub fn set_anc_mode(mode: AncMode)` that internally use `Frame`,
  `RfcommStream`, and the discovered opcodes.
- Add a long-lived `Session` type that holds the RFCOMM channel open
  and tracks the seq counter, so consumers don't pay the INIT round-
  trip on every operation.

`crates/sonyctl-app/src/ui/window.rs`:

- Replace the "Sony controls (Tier B): not yet supported" `Label` with
  a `ComboBoxText` of ANC modes + a `Scale` for ambient level.
- Wire its signals into `Control::set_anc_mode(...)` (add to
  `main.rs::Control`).

`crates/sonyctl-app/src/main.rs::Control`:

- Add `set_anc_mode` / `get_anc_state` methods that spawn onto the
  tokio runtime, mirroring the existing `connect` / `disconnect` /
  `set_profile` pattern.

---

## 10. Decisions deferred

| Topic | Current state | Trigger to revisit |
|---|---|---|
| libadwaita | Not used (host has 1.1, RS targets 1.5+) | Pop!_OS upgrade or COSMIC migration |
| `bluer` crate | Not used (raw AF_BLUETOOTH socket) | If we need GATT or BLE |
| `pipewire-rs` | Not used (`pw-dump` subprocess) | If we need streaming subscription |
| Multi-device support | Single MAC per process | When the user pairs a second headset |
| Flatpak packaging | Documented, not built | When ready to share with others |
| COSMIC port | Architecture allows it (UI/logic split) | After Pop!_OS COSMIC ships default |
| systemd user service for `sonyctl-app` | Not present | When auto-launch on session start is wanted |

---

## 11. Reference index

In order of usefulness when resuming:

1. **This file** — start here every session.
2. `docs/ROADMAP.md` — larger future work (Tauri migration, Marshall support).
3. `docs/MDR_PROBE_RESULTS.md` — what we discovered about XM6.
4. `docs/MDR_PROBE_NOTES.md` — the Android btsnoop procedure.
5. `docs/ARCHITECTURE.md` — design + concurrency model.
6. `docs/DESKTOP_APP_RESEARCH.md` — why GTK4 + why these dependencies.
7. `~/dev/bluetooth/docs/WH1000XM6_LINUX_BATTERY_INVESTIGATION.md` — the original BlueZ Battery1 RE.
8. `~/dev/bluetooth/diagnostics/wh1000xm6/<ts>/` — raw cached
   diagnostic dumps from the original session, including the SDP cache
   that gave us all 11 Sony RFCOMM channels.

External references:

- ohm-app, *Sony Headphones Bluetooth Documentation*:
  <https://ohm-app.github.io/sony-headphones-bluetooth-documentation/>
- Plutoberth/SonyHeadphonesClient — `Client/Constants.h` is the most
  useful single file for opcode constants.
- mos9527/SonyHeadphonesClient — internal `libmdr` may help once we have
  XM6 captures (no public XM6 claim, though).

---

## 12. Quick resume checklist

When you sit down to continue:

```bash
# 0. Sanity (host hasn't drifted):
ps -eo pid,cmd | grep '[b]luetoothd'   # → has --experimental
busctl introspect org.bluez /org/bluez/hci0 | grep BatteryProviderManager1

# 1. Confirm the project still builds and tests:
cd ~/dev/sonyctl
cargo test --workspace                 # → 11/11 pass

# 2. Confirm tooling reaches the live device (power the headset on first):
bluetoothctl connect AA:BB:CC:DD:EE:FF
sleep 6
./target/release/sonyctl probe --mac AA:BB:CC:DD:EE:FF
./target/release/mdr-probe --mac AA:BB:CC:DD:EE:FF
# Expect: ch 9 → ✓ valid MDR ACK

# 3. If you have an Android btsnoop file, the next ~hour of work is:
#    - decode it with `sonyctl_mdr::frame::Frame::decode`
#    - extract the SET_NCASM_PARAM bytes for each ANC mode toggle
#    - add commands.rs to sonyctl-mdr
#    - replace the Tier-B placeholder in sonyctl-app/src/ui/window.rs

# 4. If no btsnoop yet, consider:
#    - decoding the remaining manifest entries with mdr-send
#      (read-only sweep, no SET writes)
#    - implementing PropertiesChanged subscription in sonyctl-core
#      (currently we poll on a 20s idle interval — see state.rs)
```

If something looks wrong, search this document for the symptom — most
sharp edges (sequence-number gotcha, sockaddr_rc 10 vs 9 bytes,
WirePlumber giving up after one register failure, GTK consuming clap's
argv) are documented in §2, §6, or §7.
