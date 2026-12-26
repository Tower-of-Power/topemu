<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — .topsong and .topinst v10

- Authority [ADR-0018 D6](../../adr/0018-music-editor.md#d6--three-versions)

## Headers and tables

Both formats use UTF-8 TOML. Four root keys are required.

| Key | Value |
|---|---|
| `version` | Integer 10, the file schema |
| `engine` | Integer 1, the playback semantics in [engine.md](engine.md) |
| `render_profile` | `"md-va3-ntsc-v1"` or `"md-va3-pal-v1"`, selecting YM2612, Sega VDP PSG, VA3, the named clock, power-on chip state and the reference 48 kHz projection, `"ngcd-v1"` for Neo Geo CD, `"neogeo-mvs-v1"` or `"neogeo-aes-v1"` for Neo Geo cartridge, `"a2600-ntsc-v1"` or `"a2600-pal-v1"` for the Atari 2600, `"a7800-ntsc-v1"` or `"a7800-pal-v1"` for the Atari 7800, `"ngp-v1"` for the Neo Geo Pocket, `"lynx1-v1"` / `"lynx2-v1"` for the Atari Lynx, or `"gb-dmg-v1"` / `"gb-cgb-v1"` for the Game Boy / Game Boy Color |
| `target` | `"md"`, `"sms"`, `"gg"`, `"sg1000"`, `"sms-fm"`, `"sms-fm-rhythm"`, `"ngcd"`, `"neogeo"`, `"a2600"`, `"a7800"`, `"ngp"`, `"lynx"` or `"gb"` |

The 8-bit profiles share the native board audio feed and 48 kHz grid. Use
`sms-ntsc-v1` or `sms-pal-v1` with `sms`, `gg-ntsc-v1` with `gg`,
`sg1000-ntsc-v1` with `sg1000`, and `sms-fm-ntsc-v1` with either FM
layout. SMS-FM models the Japanese Master System with its built-in OPLL.
Neo Geo CD (`target = "ngcd"`, `render_profile = "ngcd-v1"`) models the
YM2610 (OPNB): four FM channels, three SSG channels and six ADPCM-A
voices over the board's 1 MiB PCM RAM. It requires schema 4.
The Atari 2600 (`target = "a2600"`) models the two TIA audio channels with
the `a2600-ntsc-v1` or `a2600-pal-v1` profile. Each profile fixes the
console clock, the 262- or 312-line field the export driver runs and the
canonical 48 kHz projection of the TIA's mono level. It requires schema 5
and the `tia` instrument kind: `waveform` is AUDC (0–15), `volume` is AUDV
(0–15), and the optional `macros` table holds `volume` (0–15), `arp`,
`pitch` and `noise` lanes. The `noise` lane replaces AUDC on each tick,
with values 0–15. The compiler maps a note to the AUDF of the waveform,
so the pitch depends on the profile clock.

The Atari 7800 (`target = "a7800"`) has two `tia` columns and four
`pokey` columns. Both kinds use the four-bit waveform, volume and macros
above. On POKEY, waveform is the high nibble of AUDC (10 for a pure tone)
and volume is the low nibble. Effect `20xx` in POKEY1 sets AUDCTL for the
whole chip from the first tick of that row until the next change. The
initial value is zero. Place joined notes on POKEY2 or POKEY4 and release
the low channel before joining.

The Neo Geo Pocket (`target = "ngp"`, `render_profile = "ngp-v1"`) models
the stereo T6W28 PSG and the board's two 8-bit direct DACs on the
12,288,000 Hz scheduler grid. It requires schema 6. Tone 1–3 and Noise use
`psg` instruments; DAC L and DAC R use `dac` instruments.
The Atari Lynx (`target = "lynx"`, `render_profile = "lynx1-v1"` or
`"lynx2-v1"`) models Mikey's four 12-bit LFSR channels on the 16,000,000 Hz
scheduler grid. It requires schema 8 and the `lynx` instrument kind:
`feedback` (0–511), `shift_init` (0–4095), `integrate` (bool), `volume`
(0–127), `pan` (0–255), and optional `macros` (`volume` 0–127, `arp`,
`pitch`, `noise` 0–511).
The Game Boy (`target = "gb"`, `render_profile = "gb-dmg-v1"` or
`"gb-cgb-v1"`) models the 4-channel APU on the 16,777,216 Hz scheduler
grid. It requires schema 9 and the `gb` instrument kind: `duty` (0–3),
`volume` (0–15), `env_pace` (0–7), `env_up` (bool), optional `length`
(0–255; masked to 6 bits on Pulse 1/2 and Noise), `sweep` (0–127, CH1
`NR10`), `noise_short` (bool, CH4 7-bit LFSR), optional `wave` (16-byte
CH3 Wave RAM array, defaulting to a 32-nibble triangle), and optional
`macros` (`volume` 0–15, `arp`, `pitch`, `noise` 0–15).

An ID is a string containing two uppercase hex digits (`00`–`FF`).
IDs are scoped to their table. Table-like values below may use inline TOML
syntax. Keys are required unless specified as optional.

| Root key | .topsong | .topinst |
|---|---|---|
| `expansion` | Optional `"none"`, `"mega-cd"` or `"x32"` for MD projects. Defaults to `"none"`. | — |
| `pwm_rate` | Optional nominal 32X rate in 8,000–48,000 Hz. Defaults to 22,050 Hz. | — |
| `instruments` | Optional table keyed by instrument ID | — |
| `samples` | Optional table keyed by sample ID | Optional table keyed by local sample ID |
| `subsongs` | Ordered array of 1–32 subsong tables | — |
| `instrument` | — | One instrument table |
| `ext` | Optional namespace table | Optional namespace table |

Missing optional tables default to empty. A subsong has these fields.

| Key | Type and bounds |
|---|---|
| `speed` | Integer 1–255, initial ticks per row |
| `grooves` | Optional table mapping groove IDs to arrays of 1–16 integer speeds in 1–255 |
| `orders` | Array of 1–256 orders, each an array of exactly one pattern ID per target channel |
| `patterns` | Array of one table per target channel, each mapping IDs to patterns of 1–256 row strings |

Both arrays use the target's channel order.

| Target | Channels in order |
|---|---|
| MD | FM1–FM6, PSG1–3, Noise |
| MD + Mega CD | MD channels followed by PCM1–8 |
| MD + 32X | MD channels followed by PWM L and PWM R |
| SMS, GG, SG-1000 | PSG1–3, Noise |
| SMS-FM | PSG1–3, Noise, FM1–FM9 |
| SMS-FM rhythm | PSG1–3, Noise, FM1–FM6, Bass Drum, Snare, Tom, Cymbal, Hi-Hat |
| Neo Geo CD | FM1–FM4, SSG1–SSG3, ADPCM-A1–ADPCM-A6 |
| Atari 2600 | AUD0, AUD1 |
| Atari 7800 | TIA0, TIA1, POKEY1, POKEY2, POKEY3, POKEY4 |
| Neo Geo Pocket | Tone 1, Tone 2, Tone 3, Noise, DAC L, DAC R |
| Atari Lynx | AUD0, AUD1, AUD2, AUD3 |
| Game Boy | Pulse 1, Pulse 2, Wave, Noise |

Each order reference must resolve in its channel table. Reusing an ID on
that channel links the pattern. An order lasts as long as its longest
referenced pattern. Shorter patterns contribute empty rows at the end.

## Instruments and samples

`kind` selects the instrument table. FM instruments can be used on FM1–FM6,
PSG instruments on the four PSG channels and DAC instruments on FM6.
On Neo Geo CD, FM instruments play FM1–FM4, PSG instruments play
SSG1–SSG3 and `adpcm-a` instruments play ADPCM-A1–ADPCM-A6. ADPCM-A
samples are encoded and packed into the 1 MiB PCM RAM at compile time;
the voice plays at the fixed ADPCM-A hardware rate.

| Kind | Fields |
|---|---|
| `"fm"` | `algorithm` and `feedback` (0–7), `ams` (0–3), `fms` (0–7), `operators`, optional `macros` |
| `"psg"` | `volume` (0–15, louder at higher values), optional `macros` |
| `"dac"` | `sample` (ID in the file), `root_note` (0–119, with C-0 at 0) |
| `"pcm"` | Same fields as DAC, for PCM1–8. |
| `"pwm"` | Same fields as DAC, for PWM L/R. |
| `"adpcm-a"` | Same fields as DAC, for ADPCM-A1–A6 (Neo Geo CD). |
| `"ym2413"` | `preset` 1–15 or 0 for a custom patch, `volume` (0–15). Preset 0 requires `custom`, the eight register bytes in address order. |
| `"rhythm"` | `volume` (0–15). The channel selects one of the chip's five rhythm voices. |
| `"lynx"` | `feedback` (0–511), `shift_init` (0–4095), `integrate` (bool), `volume` (0–127), `pan` (0–255), and optional `macros`. |
| `"gb"` | `volume` (0–15), optional `duty` (0–3), `env_pace` (0–7), `env_up` (bool), `length` (0–255), `sweep` (0–127), `noise_short` (bool), `wave` (`[u8; 16]`), and `macros`. |

`operators` contains exactly four tables in musical O1–O4 order.
Fields are integers except for boolean `am`.

| Range | Operator fields |
|---|---|
| 0–3 | `rate_scale` |
| 0–7 | `detune` |
| 0–15 | `multiplier`, `sustain_level`, `release`, `ssg_eg` |
| 0–31 | `attack`, `decay`, `sustain_rate` |
| 0–127 | `tl` |

An optional macro lane maps a lane name to a table with `values` (1–256
integers) and optional `loop_start` (zero-based index into that array).

| Lane | Instrument | Value range |
|---|---|---|
| `arp` | FM, PSG | −119 to 119 semitones |
| `pitch` | FM, PSG | −3072 to 3072 units of 1/256 semitone |
| `tl1`–`tl4` | FM | 0–127 absolute total level |
| `volume` | PSG | 0–15 absolute volume |
| `noise` | PSG noise channel | 0–7 raw PSG noise control, bits 1:0 rate, bit 2 white noise |

A sample table has `codec = "u8"` (unsigned mono PCM), integer `rate`
(1000–48000 Hz), `data` (standard canonical padded base64, no whitespace),
and `sha256` (64 lowercase hex characters of SHA-256 over decoded bytes).
An optional `loop` table has integer `start` and `end` byte offsets with
`0 <= start < end <= decoded length`. The start is included and the end
excluded. Playback starts at byte zero. The decoder checks input lengths
before allocating decoded payloads and verifies the digest after decoding.

File size is at most 16 MiB. Samples have 1–1,048,576 decoded bytes, at most
1,398,104 encoded bytes each, and 8 MiB decoded across all samples. IDs
limit each keyed table to 256 entries. Traversal stops at the independent
[engine limits](engine.md#traversal-and-diagnostics).

## Tracker row strings

Each row has a note, instrument, volume and one to four effects. Use
exactly one ASCII space between fields, with no leading or trailing space.

```ebnf
row        = note, " ", byte-field, " ", byte-field, " ", effect,
             [ " ", effect, [ " ", effect, [ " ", effect ] ] ] ;
note       = pitch, octave | "..." | "OFF" ;
pitch      = "C-" | "C#" | "D-" | "D#" | "E-" | "F-" |
             "F#" | "G-" | "G#" | "A-" | "A#" | "B-" ;
octave     = "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" ;
byte-field = hex, hex | ".." ;
effect     = command, hex, hex | "..." ;
command    = hex, [ hex ] ;
hex        = "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" |
             "8" | "9" | "A" | "B" | "C" | "D" | "E" | "F" ;
```

Placeholders omit that action. `OFF` releases the voice. `C-4 01 40 A04`
plays C-4 with instrument 01, FM volume 64 and volume slide 04. Volume
is `00`–`7F` for MD FM/DAC, `00`–`0F` on PSG/SSG channels and `00`–`1F`
on ADPCM-A channels. Instrument references
must resolve and match the channel. The [engine table](engine.md#effects)
defines which commands, argument values and channels are valid.

Neo Geo CD effect commands: arrangement and timing commands `09`, `0B`,
`0D`, `0F`, `EC` and `ED` plus volume slide `0A` are valid on all thirteen
channels. Arpeggio/portamento/vibrato `00`–`04` are valid on the melodic
FM and SSG channels only. FM channels also accept `10` (LFO), `11`
(feedback), `12`–`15` (operator TL), `21` (pan) and `61` (algorithm);
`17` and `18` are rejected. SSG channels accept `20` (mode: 0 tone,
1 noise, 2 tone+noise, 3 mute) and `22` (noise period 0–31). ADPCM-A
channels accept `21` (pan: 0 mute, 1 right, 2 left, 3 both). Canonical
output uses one digit for the base command and two for `09`, `10` and
higher. Readers also accept a leading zero for base commands. Canonical
output retains all effect columns including empty columns, writes ordered
ID tables, and omits empty optional tables.

## Extensions, migrations and saves

Duplicate keys, dangling IDs and unknown core keys are errors. An
`[ext.<namespace>]` table may contain arbitrary TOML values and child
tables. Extensions round-trip semantically and have no playback effect.
Comments and original whitespace are discarded.

The desktop editor uses `ext.editor.effect_columns` for per-channel
counts from 1 to 4, with one column when absent. Reducing the visible
count leaves any extra effect fields in the saved patterns.
`ext.editor.names` maps instrument IDs to display names.
`ext.editor.release` maps instrument IDs to per-lane release marker
indices. These mark positions in the lane editor, while engine v1 uses
the release behavior in the engine spec.

Open the declared schema, validate it and apply each migration in
sequence. Schema 3 defaults migrated projects to no expansion. The v1-to-v2 migration keeps all MD data and changes only the
schema number. V1 readers reject other target values and array dimensions,
so new target projects require v2. Schema 4 adds the Neo Geo CD target
(`"ngcd"`), the `ngcd-v1` profile and the `adpcm-a` instrument kind;
schema 3 Mega CD and 32X projects migrate unchanged, while an `ngcd`
target under schema 3 is rejected. Schema 5 adds the Atari 2600 target
(`"a2600"`), its two profiles and the `tia` instrument kind. An `a2600`
target under an older schema is rejected, and older projects migrate
unchanged. Schema 6 adds the Neo Geo Pocket target (`"ngp"`) and the
`ngp-v1` profile; an `ngp` target under an older schema is rejected, and
older projects migrate unchanged. Schema 7 adds the Neo Geo cartridge
target (`"neogeo"`, `neogeo-mvs-v1` / `neogeo-aes-v1`, `adpcm-b`); a
`neogeo` target under an older schema is rejected. Schema 8 adds the Atari
Lynx target (`"lynx"`, `lynx1-v1` / `lynx2-v1`, `lynx` instrument kind); a
`lynx` target under an older schema is rejected, and older projects migrate
unchanged. Schema 9 adds the Game Boy target (`"gb"`, `gb-dmg-v1` /
`gb-cgb-v1`, `gb` instrument kind); a `gb` target under an older schema is
rejected, and older projects migrate unchanged. Schema 10 adds `a7800`, its two
profiles and `pokey`. Earlier schemas reject this target. Newer schemas, engine
versions and unknown profiles are rejected.
Saves use the current schema and keep the engine and profile unchanged.
An engine upgrade is explicit.

Save through a temporary file in the destination directory. Read and
validate the replacement and sync its contents before renaming it over
the destination. On failure the previous successful file is retained.
Autosave with backup is part of M14-6. The crate's
[authored fixtures](../../../crates/top-music/tests/fixtures/) pin v1.
