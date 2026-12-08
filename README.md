# sonyctl

Linux and macOS desktop monitor and Tier-A controller for Sony WH-1000XM-series
headphones (and similar Bluetooth headsets).

## What you get

- `sonyctl` (CLI) — `probe`, `watch`, `list`, `explain`, `connect`,
  `disconnect`, `set-profile`.
- `sonyctl-app` — GTK4 desktop on Linux; native AppKit menu bar app on macOS.
  Battery, connection status, and connect/disconnect controls.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the design.

## Build on Linux

System dependencies (Pop!_OS 22.04 / Ubuntu 22.04+):

```bash
sudo apt install -y libgtk-4-dev libglib2.0-dev pkg-config build-essential
```

Then:

```bash
cargo build --release
./target/release/sonyctl probe --mac AA:BB:CC:DD:EE:FF
./target/release/sonyctl-app --mac AA:BB:CC:DD:EE:FF
```

## Linux host prerequisites

- BlueZ 5.56+ running with `--experimental` (otherwise `Battery1` is never
  exposed). See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §"Known
  constraints".
- PipeWire + WirePlumber 0.5+ with the native HFP/HSP backend.
- The headset must be paired and trusted in BlueZ before first run.

## Build and install on macOS

On macOS 11 or later, install a current stable Rust toolchain and Apple's Command Line Tools
(`xcode-select --install`). GTK, D-Bus, BlueZ, and Homebrew libraries are
not needed. Build on either Apple Silicon or Intel:

```bash
cargo build --workspace --release --locked
./target/release/sonyctl list
./target/release/sonyctl probe --mac AA:BB:CC:DD:EE:FF
./target/release/sonyctl watch --mac AA:BB:CC:DD:EE:FF --interval 20s
./target/release/sonyctl-app --mac AA:BB:CC:DD:EE:FF
```

To install the CLI and a locally signed app in `~/Applications/sonyctl.app`:

```bash
bash packaging/install.sh
open ~/Applications/sonyctl.app
```

Without `--mac`, the app selects a paired Sony headset. Pair the headset in
System Settings → Bluetooth first. Allow Bluetooth access when macOS asks;
when running from a terminal, check that terminal's permission under
System Settings → Privacy & Security → Bluetooth. Restart the app after
changing permission. Reverse installation with `bash packaging/uninstall.sh`.

| Feature | Linux | macOS |
|---|---|---|
| List, probe, watch, explain | BlueZ / UPower / PipeWire | IOBluetooth / System Information |
| Connect / disconnect | BlueZ | IOBluetooth |
| Battery | When published by Linux Bluetooth stack | When reported by `system_profiler` or `pmset -g accps` |
| Manual profile / codec switching | PipeWire | Managed automatically by macOS; command reports unsupported |
| Desktop app | GTK4 and StatusNotifierItem tray | Native menu bar app |
| Experimental MDR RFCOMM commands | Linux research tools | Unsupported; decoder remains usable |

macOS monitoring polls (20 seconds by default). If Bluetooth access stalls,
sonyctl reports a timeout; check Bluetooth permissions and restart the app
after resolving the system service or permission issue. Battery reporting depends
on the headset and macOS; missing battery data is shown as unavailable,
never as 0%. Linux-only snapshot fields such as PipeWire codec and BlueZ
trust remain unset on macOS. ANC/EQ and other Sony vendor controls are not
part of the macOS implementation.

## Legal / trademark notice

sonyctl is an unofficial open-source project and is not affiliated with,
endorsed by, sponsored by, or supported by Sony.

Sony, WH-1000XM, and related product names are trademarks of their
respective owners. Product names are used only to describe compatibility.

This project does not contain Sony firmware, Sony application code,
Sony assets, or proprietary Sony documentation.

## Safety notice

This software is provided as-is. Some commands may change headset settings.
Use it only with devices you own or are authorized to control. Firmware
updates may change behavior. Use at your own risk.

## License

MIT — see [`LICENSE`](LICENSE).
