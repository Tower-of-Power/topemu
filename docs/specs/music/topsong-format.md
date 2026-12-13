<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — .topsong and .topinst v1

- Authority [ADR-0018 D6](../../adr/0018-music-editor.md#d6--three-versions)

## Headers and tables

Both formats use UTF-8 TOML. Four root keys are required.

| Key | V1 value |
|---|---|
| `version` | Integer 1, the file schema |
| `engine` | Integer 1, the playback semantics in [engine.md](engine.md) |
| `render_profile` | `"md-va3-ntsc-v1"` or `"md-va3-pal-v1"`, selecting YM2612, Sega VDP PSG, VA3, the named clock, power-on chip state and the reference 48 kHz projection |
| `target` | `"md"` |

An ID is a string containing two uppercase hex digits (`00`–`FF`).
IDs are scoped to their table. Table-like values below may use inline TOML
syntax. Keys are required unless specified as optional.

| Root key | .topsong | .topinst |
|---|---|---|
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
| `orders` | Array of 1–256 orders, each an array of exactly ten pattern IDs |
| `patterns` | Array of ten tables, each mapping IDs to patterns of 1–256 row strings |

The channel sequence for both arrays is FM1–FM6, PSG tone 1–3, PSG noise.
Each order reference must resolve in its channel table. Reusing an ID on
that channel links the pattern. An order lasts as long as its longest
referenced pattern. Shorter patterns contribute empty rows at the end.

## Instruments and samples

`kind` selects the instrument table. FM instruments can be used on FM1–FM6,
PSG instruments on the four PSG channels and DAC instruments on FM6.

| Kind | Fields |
|---|---|
| `"fm"` | `algorithm` and `feedback` (0–7), `ams` (0–3), `fms` (0–7), `operators`, optional `macros` |
| `"psg"` | `volume` (0–15, louder at higher values), optional `macros` |
| `"dac"` | `sample` (ID in the file), `root_note` (0–119, with C-0 at 0) |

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
is `00`–`7F` for FM/DAC and `00`–`0F` for PSG. Instrument references
must resolve and match the channel. The [engine table](engine.md#effects)
defines which commands, argument values and channels are valid. Canonical
output uses one digit for the base command and two for `09`, `10` and
higher. Readers also accept a leading zero for base commands. Canonical
output retains all effect columns including empty columns, writes ordered
ID tables, and omits empty optional tables.

## Extensions, migrations and saves

Duplicate keys, dangling IDs and unknown core keys are errors. An
`[ext.<namespace>]` table may contain arbitrary TOML values and child
tables. Extensions round-trip semantically and have no playback effect.
Comments and original whitespace are discarded.

The desktop editor uses `ext.editor.effect_columns` for ten per-channel
counts from 1 to 4, with one column when absent. Reducing the visible
count leaves any extra effect fields in the saved patterns.
`ext.editor.names` maps instrument IDs to display names.
`ext.editor.release` maps instrument IDs to per-lane release marker
indices. These mark positions in the lane editor, while engine v1 uses
the release behavior in the engine spec.

Open the declared schema, validate it and apply each migration in
sequence. V1 is the only published schema, so its chain has zero steps.
Newer schemas, engine versions and unknown profiles are rejected.
Saves use the current schema and keep the engine and profile unchanged.
An engine upgrade is explicit.

Save through a temporary file in the destination directory. Read and
validate the replacement and sync its contents before renaming it over
the destination. On failure the previous successful file is retained.
Autosave with backup is part of M14-6. The crate's
[authored fixtures](../../../crates/top-music/tests/fixtures/) pin v1.
