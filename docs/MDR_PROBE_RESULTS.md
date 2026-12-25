# MDR Probe Results — WH-1000XM6

> Captured 2026-05-01 against `AA:BB:CC:DD:EE:FF` from this Pop!_OS host.

## 1. Channel and framing — confirmed

- **MDR control channel = RFCOMM channel 9.**
  UUID `956c7b26-d49a-4ba8-b03f-b17d393cb6e2`. The other 10 Sony vendor
  RFCOMM channels in the SDP either reject our INIT frame or return a
  different (unknown) framing. None of the previously documented Sony
  control UUIDs (`96cc203e-…` v1, `74ec2172-…` v2) is in the XM6 SDP.
- **Wire framing identical to XM3/XM4/XM5** per the ohm-app spec:
  `SOF 0x3e | data_type | seq | length(u32 BE) | payload | checksum |
  EOF 0x3c`, with 0x3C/0x3D/0x3E byte-escaped via `0x3D | byte ^ 0x10`,
  checksum = sum-mod-256 of (data_type, seq, length-bytes, payload).
- **Sequence number** alternates per direction: client sends seq=N, server
  ACKs with seq=(N XOR 1). The first command after the INIT exchange must
  be sent with `seq=1` (since the server's ACK was `seq=1`); subsequent
  commands toggle. Frames sent with the wrong seq are silently dropped —
  this trapped us early. `mdr-send --seq 0x01` is the workaround.
  An ACK carries the sequence number expected next, in both directions, so
  our ACKs must also flip the received bit.

## 2. Verified data_type values

Confirmed by observation against the live XM6:

| value | meaning | seen as |
|---:|---|---|
| `0x00` | DATA / INIT-family | request |
| `0x01` | ACK | reply |
| `0x0c` | DATA_MDR / COMMAND_1 | both directions for GET/SET |

`0x0e` (DATA_MDR_NO2 / COMMAND_2) carries the second message table, such as
the device list (§13). `0x0d` (DATA_COMMON) is accepted syntactically but
produced no observed reply on the GETs we tried.

## 3. Response shape

Every GET that produced a data reply followed the same envelope:

```
data_type=0x0c  seq=1
payload = [response_opcode, 0x02, …data…]
```

`response_opcode = request_opcode + 1`. The `0x02` second byte is a
generic "GET response" marker — it echoes the `0x02` we send in our
request payload's second position. So a request `[CMD, 0x02]` produces a
reply `[CMD+1, 0x02, …]`.

Every command we send is also acknowledged with a separate
`data_type=0x01` empty-payload ACK, sent before the data response.
The headset re-sends a data frame about every 750 ms until it receives a
correct ACK. (The 3× repeats seen originally were caused by our ACKs echoing
the sequence number instead of flipping it.)

## 4. Confirmed GET opcodes (with `data_type=0x0c, seq=1, payload=[CMD, 0x02]`)

| GET cmd | Resp cmd | Payload bytes (hex)                                                                                                | Decoded |
|---:|---:|---|---|
| `0x06` | `0x07` | `2c` followed by 44 (cmd, sub) pairs (88 bytes) | **GET_CAPABILITIES** — manifest of all supported commands |
| `0x12` | `0x13` | `10` | **GET_BATTERY_LEVEL** (?) — value 0x10 = 16. But our headset is at 78%. So this is something else. |
| `0x22` | `0x23` | `00 00` | unknown flag/state |
| `0x30` | `0x31` | `03 00 01 00` | unknown — looks like a count/version pair |
| `0x36` | `0x37` | length-prefixed strings: `HP002`, `MDRID298400`, `CE7`, `0000000005094931`, hash `7E656CE196F7FBD3` | **GET_DEVICE_INFO** |
| `0xb0` | `0xb1` | `cd 71` | unknown — value 0xcd71 |
| `0xd2` | `0xd3` | `01` | unknown bool/flag, currently `true` |
| `0xe2` | `0xe3` | `00 00` | unknown |
| `0xf0` | `0xf1` | `01 05 0f 1e` | **GET_AUTO_POWER_OFF_OPTIONS** — list of allowed timer values: 1, 5, 15, 30 (minutes). Classic Sony XM behaviour. |

## 5. Capability manifest decoded

The response to `GET_CAPABILITIES (0x06)` contains 44 pairs after the
count byte `0x2c`. Each pair appears to be `(response_opcode, parameter_kind)`:

```
10 ff   12 ff   13 ff   14 ff   15 ff   16 ff   17 ff   23 ff
25 38   27 ff   20 ff   57 13   6d 0b   71 02   90 ff   a1 14
c1 ff   c2 ff   e2 1d   f1 3a   fc 0d   69 2c   f9 43   d1 3d
d3 2b   94 ff   41 31   42 3c   44 ff   ff 2f   d2 22   19 ff
eb 10   e5 11   e6 0e   e7 1c   fd 2d   b6 19   b0 44   b2 45
b8 21   b7 17   34 41   f4 25
```

`0xff` in the second byte appears for response opcodes that take no
sub-parameter (simple boolean/flag). The other values are likely the
"parameter kind" tag that should appear in the matching SET payload.

The presence of `0x69 0x2c` is significant: per Plutoberth's
`Constants.h`, `NCASM_SET_PARAM = 0x68`, so `0x69` is the **NCASM
notification/response** opcode. The pair `(0x69, 0x2c)` says the
parameter kind for NCASM is `0x2c`.

## 6. NCASM (ANC / Ambient Sound) — fully decoded (2026-05-02)

Decoded from an Android btsnoop capture of Sony Sound Connect against
the live XM6 (`captures/btsnoop_hci.log`, 11 user-driven actions). All
NCASM frames travel on `data_type=0x0c`. The 9-byte payload is:

```
[0x68, 0x19, P, B, M, V, L, A, 0x00]   ← SET request   (TX, opcode 0x68)
[0x66, 0x19]                            ← GET request   (TX, opcode 0x66; 2 bytes)
[0x67, 0x19, P, B, M, V, L, A, 0x00]   ← GET response  (RX, opcode 0x67)
[0x69, 0x19, P, B, M, V, L, A, 0x00]   ← async notify  (RX, opcode 0x69, after each SET)
```

| field | byte | values | meaning |
|---|---:|---|---|
| opcode | 0 | `0x66` / `0x67` / `0x68` / `0x69` | get / get-resp / set / notify |
| sub | 1 | `0x19` | XM6 NCASM param kind (XM3/4 used `0x02`) |
| P | 2 | `1` / `0` | `1` = persist/commit; `0` = preview frame during slider drag |
| B | 3 | `1` / `0` | NC-or-Ambient feature **enabled** (`0` = "Off" mode) |
| M | 4 | `1` / `0` | mode select: `1` = Ambient Sound, `0` = Noise Cancelling |
| V | 5 | `1` / `0` | Voice Passthrough / Focus on Voice |
| L | 6 | `0x01..0x14` | ambient sound level (1..20) |
| A | 7 | `1` / `0` | Auto Ambient Sound (adaptive control) |
| sensitivity | 8 | `0x00` | auto-ambient sensitivity; `0x00` in every capture (see §12) |

Practical mappings (use `P=1` for explicit user actions):

| desired state | bytes (hex) |
|---|---|
| Off                      | `68 19 01 00 ?? ?? ?? ?? 00` |
| Noise Cancelling         | `68 19 01 01 00 00 14 00 00` |
| Ambient Sound, level 20  | `68 19 01 01 01 00 14 00 00` |
| Ambient + voice focus    | `68 19 01 01 01 01 14 00 00` |
| Auto Ambient Sound on    | `68 19 01 01 01 00 14 01 00` |

(`??` above means "preserves prior value when the device is Off"; on
`B=0` the remaining flags echo the last committed state.)

Note that the manifest pair `(0x69, 0x2c)` did **not** match the
observed sub-byte `0x19`. Hypothesis: `0x2c` in the manifest is an XM6
"capability/version" tag, not the on-wire sub-byte. The on-wire sub for
XM6 is empirically `0x19`.

The Sound Connect app sends a flurry of preview frames (`P=0`) while
the user drags the ambient slider, then a single commit frame (`P=1`)
on release. For our CLI/GUI we only need the commit form.

## 7. Tools shipped

```
mdr-probe       Sweep all Sony RFCOMM channels, find the MDR responder.
mdr-handshake   Send INIT_REQUEST, listen for follow-up frames.
mdr-send        Send one user-specified frame, listen for replies.
                  Use this for opcode discovery once channel is known.
```

Example reproduction:

```bash
# Confirm the channel:
target/release/mdr-probe --mac AA:BB:CC:DD:EE:FF

# Read the device info:
target/release/mdr-send --mac AA:BB:CC:DD:EE:FF \
    --data-type 0x0c --seq 0x01 --payload 3602
# → response payload: 37 02 05 48 50 30 30 32 …
#   ASCII: "HP002 MDRID298400 CE7 0000000005094931 7E656CE196F7FBD3"

# Read the capability manifest:
target/release/mdr-send --mac AA:BB:CC:DD:EE:FF \
    --data-type 0x0c --seq 0x01 --payload 0602
```

## 8. Btsnoop reproduction

The decoder is shipped as `mdr-decode-snoop`:

```bash
# capture (Samsung S26 Ultra example):
adb shell settings put global bluetooth_btsnoop_default_mode full
adb shell svc bluetooth disable && adb shell svc bluetooth enable
# … connect headset to phone, drive Sound Connect …
adb shell svc bluetooth disable    # flush snoop buffer
adb bugreport capture.zip
unzip capture.zip 'FS/data/log/bt/btsnoop_hci.log'
mv FS/data/log/bt/btsnoop_hci.log .

# decode:
target/release/mdr-decode-snoop --file btsnoop_hci.log
target/release/mdr-decode-snoop --file btsnoop_hci.log --data-type 0x0c
```

The decoder reassembles ACL fragments → L2CAP PDUs and extracts MDR
frames by SOF byte + checksum (no RFCOMM parsing needed; the checksum
makes false positives effectively impossible). Output columns:
`[time] DIR hdl=… cid=… type=… seq=… len=… payload=…`.

On Samsung One UI 8 / Android 16 the snoop file is at
`/data/log/bt/btsnoop_hci.log` (not the AOSP-default
`/data/misc/bluetooth/logs/`). Bugreport collects it. The
"Enable Bluetooth HCI snoop log" UI toggle stores the level under the
**global** setting `bluetooth_btsnoop_default_mode` (`empty` / `filtered`
/ `full`). The secure-namespace `bluetooth_hci_log` flag is *not* the
authoritative key on Samsung — setting it has no effect; you must set
the global key (or use the UI toggle).

## 9. Pulled forward: feature names from the device

`MDRID298400` is the XM6's MDR catalogue ID. It is searchable in
existing reverse-engineering forums; matching to the same ID in any of
the Plutoberth/mos9527 issues will sometimes turn up half-working
recipes from other contributors. Worth a 10-minute search before
starting the btsnoop capture.

## 10. Closing the loop into `sonyctl-app`

Once we have a confirmed `set_anc_mode(mode)` + `get_anc_state()` API in
`sonyctl-mdr`, the `sonyctl-app` window's "Sony controls (Tier B)"
placeholder becomes a real row group:

- Mode dropdown: Off / Noise Cancelling / Ambient Sound
- Ambient slider (when ASM is selected)
- "Speak-to-Chat" toggle

…served by a single `tokio` task that holds the RFCOMM channel open and
proxies SET/GET calls. The control crate (`sonyctl-control` or merged
into `sonyctl-mdr`) gets the `set_*` / `get_*` methods.

## 11. Equalizer — decoded (2026-12-08)

The XM6 uses EQEBB with sub-byte `0x04` (`PRESET_EQ_AND_ERRORCODE`) on
`data_type=0x0c`. Captured live:

| request | reply | meaning |
|---|---|---|
| `50 04 00` | `51 04 0a 0d 09 (id, name length, name)×9` | 10 bands, 13 steps, 9 presets (names are empty) |
| `5a 04` | `5b 04 0a (01, Hz u16 BE)×10` | 31, 63, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz |
| `52 04` | `53 04 E n reasons…` | `E=0` available; reason 0 = call, 1 = demo, 2 = listening mode |
| `56 04` | `57 04 preset 0a band×10` | current state; band byte = level + 6, level −6..+6 |
| `58 04 preset 00` | `59 04 …` notify | select a preset |
| `58 04 preset 0a band×10` | ACK only if the preset is already active | store bands in a custom slot |

Presets: `00` Off, `30` Heavy, `31` Clear, `32` Hard, `33` Soft, `20` Game,
`a0` Custom, `a1` Custom 1, `a2` Custom 2. Because band changes within the
active preset are not announced, read the state back to confirm a write.

The reason codes come from public protocol notes and have not been observed
live.

## 12. NCASM and session notes (2026-12-08)

- The last NCASM byte is the auto-ambient sensitivity; preserve it on writes.
- Ambient level, voice, and auto are ignored while the mode is Off.
- Only one MDR session is accepted at a time. While a phone holds it, or during
  a call, the headset refuses channel 9 or leaves the request unanswered.

## 13. Codec and multipoint (2026-12-08)

| type | request | reply | meaning |
|---|---|---|---|
| `0x0c` | `12 02` | `13 02 codec` | `01` SBC, `02` AAC, `10` LDAC, `20` aptX, `21` aptX HD, `30` LC3 |
| `0x0e` | `36 02` | `37 02 n records… playing` | paired devices |
| `0x0e` | `3c 01 address` | `3d 01 result address` | play from a connected device |

A device record is a 17-character ASCII address, a status byte (0 = not
connected), a 3-byte class of device (the second byte holds the major class),
a name length, and a UTF-8 name. The device whose status equals the trailing
byte is playing.

Switch results: 0 success, 1 failed, 2 on a call, 3 no A2DP connection,
4 voice assistant active. Success was verified in both directions on a live
headset; AAC is the only codec seen live.

## 14. DSEE (2026-12-08)

| request | reply | meaning |
|---|---|---|
| `e0 01` | `e1 01 kind` | `00` DSEE HX, `01` DSEE, `02` DSEE Extreme (XM6), `03` DSEE Ultimate |
| `e2 01` | `e3 01 status` | `00` = can be changed now |
| `e6 01` | `e7 01 value` | `00` off, `01` on (automatic) |
| `e8 01 value` | ACK; confirm with `e6 01` | change the setting |
| `12 03` | `13 03 kind effect` | `00` off, `01` applied, `02` not applicable to the current audio |

## 15. General settings and sidetone (2026-12-25)

The capability manifest's `d1`, `d2`, and `d3` entries are general-setting
slots. Each names itself, so look a setting up by name rather than by slot.
On `data_type=0x0c`:

| request | reply | meaning |
|---|---|---|
| `d0 slot 00` | `d1 slot type format len subject len summary` | type `00` on/off, `01` list; format `01` = names are keys; `00` = no display language |
| `d2 slot` | `d3 slot status` | `00` = can be changed now |
| `d6 slot` | `d7 slot 00 value` | `00` on, `01` off |
| `d8 slot 00 value` | `d9 slot 00 value` notify | change an on/off setting |

The XM6 reports `d1` `SIDETONE_SETTING` ("Capture Voice During a Phone
Call" in Sound Connect), `d2` `MULTIPOINT_SETTING`, and `d3`
`TOUCH_PANEL_SETTING`, all on/off. Slot `d4` is acknowledged but not
answered. Sidetone was switched in both directions on a live headset.
Names and layouts follow `mos9527/SonyHeadphonesClient` (`GsRetCapability`,
`GsSetParamBoolean`).
