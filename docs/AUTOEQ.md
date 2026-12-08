# AutoEq profiles for the WH-1000XM6

The built-in curves come from [AutoEq](https://github.com/jaakkopasanen/AutoEq)
(MIT, © Jaakko Pasanen) at commit `7ae0f56`. AutoEq has two Bluetooth
measurements of the XM6, by Kuulokenurkka and Super Review. They differ a lot
above 8 kHz, so treble correction is uncertain.

AutoEq's published ten-band gains go beyond the headset's ±6 range. Instead of
clipping them, each profile was fitted to AutoEq's smoothed error curve using
whole steps from −6 to +6:

- ten peaking filters, Q 1.41, one step assumed to be 1 dB
- full weight 30 Hz–6 kHz, half to 10 kHz, a tenth to 16 kHz
- overall level free, with small penalties for large gains and for boost

| Profile | Measurement | Target | RMS error | Peak boost |
|---|---|---|---:|---:|
| `harman` | Kuulokenurkka | Harman over-ear 2018 | 0.71 dB | 3.9 dB |
| `harman-bass` | Kuulokenurkka | Harman, bass shelf +3 dB | 0.68 dB | 3.7 dB |
| `harman-light` | Kuulokenurkka | Harman, bass shelf −3 dB | 0.74 dB | 3.9 dB |
| `neutral` | Kuulokenurkka | oratory1990 optimum hi-fi | 0.75 dB | 4.2 dB |
| `harman-super-review` | Super Review | Harman over-ear 2018 | 0.87 dB | 4.8 dB |
| `harman-average` | mean of both | Harman over-ear 2018 | 0.60 dB | 5.4 dB |

Errors are against the model above, not measured on a headset. Sony's actual
filter shapes and step size are undocumented, and the headset has no preamp
setting, so boosts may distort on loud tracks.

Imported `FixedBandEQ.txt` files are rounded and clipped to ±6, not refitted.
