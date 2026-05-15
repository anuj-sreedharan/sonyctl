# Sony MDR / WH-1000XM6 Reverse Engineering — Field Notes

## TL;DR

`sonyctl-mdr` is a research crate. It implements the **MDR frame codec** that
the Sony Sound Connect (formerly Headphones Connect) app uses to talk to
WH-1000XM-series headphones over RFCOMM, plus a small probing binary
(`mdr-probe`).

The XM3/XM4/XM5 framing is publicly documented by the
[ohm-app project](https://ohm-app.github.io/sony-headphones-bluetooth-documentation/).
The **WH-1000XM6 has not been reverse-engineered publicly as of mid-2026**.
This crate bets that the XM6 keeps the same framing but reshuffles the
RFCOMM channel layout. `mdr-probe` exists to confirm or refute that bet.

## SDP map of this WH-1000XM6 (decoded from BlueZ cache)

`/var/lib/bluetooth/<adapter>/cache/AA:BB:CC:DD:EE:FF` (root-owned). Each
Sony service record carries an L2CAP→RFCOMM stack: `1900 03 08 <ch>`.

| ch | UUID | Likely role |
|---:|---|---|
| 1  | `0x111E` Handsfree | HFP gateway (battery via `+IPHONEACCEV` / `+BIEV`) |
| 2  | `0x1108` Headset   | HSP |
| 9  | `956C7B26-…` | unknown vendor — candidate |
| 12 | `F76ACB00-…` | unknown vendor — candidate |
| 13 | `45C93E07-…` | unknown vendor — candidate |
| 14 | `443CCE33-…` | unknown vendor — candidate |
| 19 | `F8D1FBE4-…` | unknown vendor — candidate |
| 20 | `81C2E72A-…` | unknown vendor — candidate |
| 21 | `8901DFA8-…` | unknown vendor — candidate |
| 23 | `DF21FE2C-…` | unknown vendor — candidate |
| 25 | `9B26D8C0-…` | unknown vendor — candidate |
| 26 | `F7A96061-…` | unknown vendor — candidate |
| 27 | `2573F2DD-…` | unknown vendor — candidate |
| 30 | `00000000-deca-fade-deca-deafdecacaff` | Apple iAP (MFi) — **not** MDR |

None of these UUIDs match the previously-documented Sony "advanced controls
v1" (`96cc203e-…`) or "v2" (`74ec2172-…`). XM6 is a third generation of
the UUID layout.

## How `mdr-probe` decides what's the MDR channel

It opens RFCOMM to each candidate channel and writes a single
`INIT_REQUEST` frame:

```
SOF 3e | data_type 00 | seq 00 | length 00 00 00 02 | payload 00 00 |
checksum 02 | EOF 3c
```

A correctly-behaving MDR responder replies with either:

- an **ACK** frame (`data_type=0x01`, payload echoes back), or
- an **INIT_REPLY** (`data_type=0x01`, payload `[0x01, …]`).

The prober decodes the response with `Frame::decode`. Three outcomes per
channel:

- `✓ MDR frame …` — channel is a valid MDR responder.
- `? read N bytes, no valid frame` — the channel responded with non-MDR
  bytes (could be an iAP / control/notification protocol with different
  framing).
- `· connect OK, no response` — channel accepted the connection but
  ignored our frame (likely waiting for a different protocol's handshake).

## Running it

```bash
# 1. Power the headset on and ensure it's connected:
bluetoothctl connect AA:BB:CC:DD:EE:FF

# 2. Verify Connected=true:
busctl get-property org.bluez \
  /org/bluez/hci0/dev_80_99_E7_F9_DD_CF \
  org.bluez.Device1 Connected
# Expect: b true

# 3. Probe:
cargo run -p sonyctl-mdr --bin mdr-probe -- --mac AA:BB:CC:DD:EE:FF

# Optional: focus on a single channel and show raw bytes:
cargo run -p sonyctl-mdr --bin mdr-probe -- \
  --mac AA:BB:CC:DD:EE:FF --channels 26 --raw
```

If the prober reports zero hits, the framing on XM6 is genuinely different
and we need the Android capture path below.

## Plan B: Android Bluetooth HCI snoop

The "official" reverse-engineering path. The Sony Sound Connect app on
Android speaks the protocol; we capture every byte and decode it.

### Setup (5 minutes, once)

On the Android phone you use to control the WH-1000XM6:

1. Settings → About phone → tap *Build number* seven times to enable
   developer options.
2. Settings → System → Developer options → enable **Bluetooth HCI snoop log**.
3. Toggle Bluetooth off then on.
4. Connect the WH-1000XM6 to the phone normally.

### Capture

1. Open the Sony Sound Connect app, wait until it shows the headset.
2. Toggle each ANC mode you want to identify (Off → ANC → Ambient Sound →
   Wind Noise Reduction). Wait ~3 seconds between toggles so the frames
   are clearly separated in the trace.
3. Move the ambient sound slider end-to-end.
4. Toggle "Speak-to-Chat" on/off.
5. Optionally, change the EQ preset and note the order.
6. Force-stop Bluetooth (Settings → Apps → Bluetooth → Force stop) to flush
   the snoop buffer.

### Pull and decode

```bash
adb bugreport bluetooth-bugreport.zip
unzip -p bluetooth-bugreport.zip 'FS/data/misc/bluetooth/logs/btsnoop_hci.log' \
  > btsnoop_hci.log
wireshark btsnoop_hci.log
```

In Wireshark, filter on:

```
bthci_acl
```

Then look for **RFCOMM Information** frames whose payload starts with `3e`
(SOF). Right-click → "Decode As…" → RFCOMM channel → Bluetooth RFCOMM if
needed. The payload is exactly what `Frame::decode` will parse.

### What you're looking for

For ANC specifically:
- `data_type = 0x0c` (NCASM_PARAM) — set noise-cancel/ambient-sound mode.
  Expected payload format (per ohm-app for XM4):
  `[0x68, 0x02, MODE, NC_ON, AMBIENT_LEVEL, FOCUS_ON_VOICE]`
- The exact payload tail bytes are the ANC opcodes you want.

Diff the captured frames against the
[NCASM_PARAM tables in the ohm-app docs](https://ohm-app.github.io/sony-headphones-bluetooth-documentation/Spec/Tables/NCASM_PARAM/).
If the layout matches: we're done — port the table into `sonyctl-mdr` as
data and we have ANC control. If it differs: we have a new field/byte to
identify, but the framing is solid.

## What we will *not* do

- **No writes to vendor RFCOMM channels** outside `mdr-probe`'s
  `INIT_REQUEST` until we have positive identification. The XM-series
  reportedly factory-resets if it receives malformed proprietary frames at
  certain DSP states.
- **No fuzzing.** That's a good way to brick the headset's pairing list.
- **No Apple iAP probing.** Channel 30 is Apple-only; sending random bytes
  to it can fail authentication and lock us out for the session.

## Roadmap

1. Run `mdr-probe` once the headset is connected. Document which channel
   replies. → `docs/MDR_PROBE_RESULTS.md` (created on first successful run).
2. If a channel replies, try sending `GET_BATTERY_LEVEL` (well-known across
   the XM-series) to triple-check the framing.
3. Capture Sony Sound Connect on Android per the Plan B procedure.
4. Decode the ANC frames; encode them as a `set_anc_mode(mode)` API in
   `sonyctl-mdr`.
5. Wire the API into `sonyctl-app`'s "Tier B" placeholder.
