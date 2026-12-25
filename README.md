<p align="center">
  <img src="docs/images/icon.png" width="112" alt="">
</p>

<h1 align="center">sonyctl</h1>

<p align="center">
  Control Sony WH-1000XM6 headphones from macOS or Linux, without the phone app.
</p>

<p align="center">
  <img src="docs/images/menu.png" width="250" alt="Menu bar app showing battery, codec, playback device, noise control, equalizer, and DSEE">
  <img src="docs/images/equalizer.png" width="290" alt="Equalizer menu with presets and ten band sliders">
  <img src="docs/images/autoeq.png" width="220" alt="AutoEq menu with six profiles, file import, and restore">
</p>

sonyctl is a native menu bar app on macOS, a GTK4 app on Linux, and a
command-line tool on both. It talks to the headphones directly over Bluetooth:
no account, no telemetry, no network access.

## Features

| | macOS app | Linux app | Command line |
|---|:---:|:---:|:---:|
| Battery and connection status | ✓ | ✓ | ✓ |
| Connect and disconnect | ✓ | ✓ | ✓ |
| Noise cancelling, ambient sound, voice focus | ✓ | ✓ | ✓ |
| Equalizer presets and custom bands | ✓ | ✓ | ✓ |
| [AutoEq](docs/AUTOEQ.md) profiles and file import | ✓ | – | ✓ |
| DSEE upscaling | ✓ | – | ✓ |
| Hear your own voice during calls (sidetone) | ✓ | – | ✓ |
| Codec in use, as reported by the headset | ✓ | – | ✓ |
| Switch playback between connected devices | ✓ | – | ✓ |
| Audio profile and codec selection | – | ✓ | Linux only |

### Compatibility

The sound controls are developed and tested on a **WH-1000XM6**. Other Sony
models may use different commands. Battery and connection features work with
other Bluetooth headsets too.

## Install on macOS

Requires macOS 11 or later (Apple silicon or Intel), a current stable
[Rust toolchain](https://rustup.rs), and Apple's Command Line Tools
(`xcode-select --install`).

```bash
git clone https://github.com/anuj-sreedharan/sonyctl.git
cd sonyctl
bash packaging/install.sh
open ~/Applications/sonyctl.app
```

Pair the headphones in System Settings → Bluetooth first, and allow Bluetooth
access when asked. The app is signed locally, so macOS may ask again after you
reinstall it.

The script also installs the `sonyctl` command in `~/.cargo/bin`. When you use
it, your terminal needs Bluetooth access under System Settings → Privacy &
Security → Bluetooth.

## Install on Linux

Requires a current stable Rust toolchain and, on Pop!_OS or Ubuntu 22.04+:

```bash
sudo apt install -y libgtk-4-dev libglib2.0-dev libdbus-1-dev pkg-config build-essential
git clone https://github.com/anuj-sreedharan/sonyctl.git
cd sonyctl
bash packaging/install.sh                  # desktop app
cargo install --path crates/sonyctl-cli    # command line
```

You also need:

- BlueZ 5.56+ running with `--experimental`; otherwise it never publishes the
  battery level. See "Known constraints" in
  [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
- PipeWire and WirePlumber 0.5+ with the native HFP/HSP backend.
- The headphones paired and trusted in BlueZ.

To remove the app on either system, run `bash packaging/uninstall.sh`.

## Command line

Find the headphones' address with `sonyctl list`, then:

```bash
MAC=AA:BB:CC:DD:EE:FF

sonyctl probe --mac $MAC                      # battery and connection
sonyctl watch --mac $MAC --format json        # keep reporting changes

sonyctl anc --mac $MAC nc                     # or: ambient, off
sonyctl anc --mac $MAC ambient --level 12 --voice on

sonyctl eq --mac $MAC clear
sonyctl eq --mac $MAC custom --autoeq harman
sonyctl eq --mac $MAC "custom 1" --bands=4,3,0,0,-1,0,0,1,2,2

sonyctl dsee --mac $MAC on
sonyctl sidetone --mac $MAC off               # "Capture Voice During a Phone Call"
sonyctl devices --mac $MAC --switch "My iPhone"
```

`anc`, `eq`, `dsee`, `sidetone`, and `devices` print the current state when
given only `--mac`. Also available: `connect`, `disconnect`, `explain` (why the
battery level is missing), and `set-profile` (Linux). Run
`sonyctl <command> --help` for every option.

## Good to know

- **Custom curves are overwritten.** `--bands` and `--autoeq` replace the curve
  stored in that custom preset. The command line prints the old one, and the
  macOS app can restore it after applying an AutoEq profile. Factory presets
  cannot be changed.
- **AutoEq profiles are approximations.** They are fitted to the headset's ten
  bands and ±6 range. [`docs/AUTOEQ.md`](docs/AUTOEQ.md) explains how, and
  lists the limits.
- **Ambient options need ambient mode.** The headset ignores level, voice, and
  auto changes while noise control is off.
- **Switching needs a connected device.** Playback can only move to a device
  that is already connected to the headphones.

## Troubleshooting

| Problem | Try |
|---|---|
| "Headset controls are busy" | The headset accepts one controller at a time. End any call, or close Sound Connect on your phone. The desktop apps release their connection after 10 idle seconds. |
| Sound controls missing from the menu | Reopen the menu. They appear once the headset has answered. |
| Bluetooth operation timed out (macOS) | Check System Settings → Privacy & Security → Bluetooth, then restart the app. |
| Battery unavailable | Run `sonyctl explain --mac …` for the reason. |

## Development

```bash
cargo build --workspace --locked
cargo test --workspace --locked       # no headphones needed
cargo clippy --workspace --all-targets
```

| Path | Contents |
|---|---|
| `crates/sonyctl-mdr` | Sony's control protocol, RFCOMM transports, and protocol research tools |
| `crates/sonyctl-core` | Battery, connection, and audio profile backends |
| `crates/sonyctl-cli` | The `sonyctl` command |
| `crates/sonyctl-app` | The macOS (AppKit) and Linux (GTK4) apps |
| `packaging` | Install scripts, bundle metadata, and the app icon |

[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) covers the design, and
[`docs/MDR_PROBE_RESULTS.md`](docs/MDR_PROBE_RESULTS.md) documents the XM6
protocol, with captured payloads.

## Credits

- Forked from [sevsev9/sonyctl](https://github.com/sevsev9/sonyctl), which
  decoded the XM6's control channel and noise-control commands.
- Headphone correction data from
  [AutoEq](https://github.com/jaakkopasanen/AutoEq) by Jaakko Pasanen (MIT).
- Protocol notes cross-checked against
  [SonyHeadphonesClient](https://github.com/mos9527/SonyHeadphonesClient),
  [overheard](https://github.com/andreabedini/overheard), and
  [xm6-control](https://github.com/ruimartins23/xm6-control).

## Legal

sonyctl is an unofficial open-source project and is not affiliated with,
endorsed by, sponsored by, or supported by Sony. Sony, WH-1000XM, DSEE, and
related names are trademarks of their respective owners, used only to describe
compatibility. This project contains no Sony firmware, application code,
assets, or proprietary documentation.

The software is provided as is and changes settings on your headphones. Use it
only with devices you own or are authorized to control, and at your own risk;
firmware updates may change how it behaves.

Licensed under the MIT License. See [`LICENSE`](LICENSE).
