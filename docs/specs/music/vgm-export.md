<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — VGM and VGZ export

- Status: M14-9 implements the MD subset and checks it against L1.
  Neo Geo CD (YM2610) export follows the same L1 checks; other targets
  follow their system cuts.
- No Atari 2600 export: the TIA has no VGM chip, so the exporter reports
  that and the user exports a cartridge or renders audio.
- No Neo Geo Pocket export in this cut: the board's direct DACs (`$A2`/`$A3`)
  and `$B8` source switch have no VGM commands, so the exporter refuses VGM
  and the user renders audio or exports the shared-RAM image.
- Authority: [ADR-0018 D5](../../adr/0018-music-editor.md#d5--exactness-boundaries)
- Format reference: [public VGM 1.71 specification][vgm]

## Logical projection

Walk the EventLog in `(time, seq)` order. Resolve a YM data strobe against
the shared YM address selection and emit `(chip, bank, register, value)`
at the data strobe time. Omit isolated address selects whose only effect
is to select a register. Preserve PSG input bytes and applicable stereo
routing commands. Normalize supported sample loads to chip, address or
bank, payload and logical load time. Diagnose traces with latch effects
or device behaviour the projection cannot express.

On MD the selected bank determines the target of an ordinary FM write,
including if the data port names the other bank. Global writes require
part A on both strobes. The exporter rejects data without a selection,
unmapped or unsupported register targets, and YM strobe sequences that
can interfere during capture or commit. It allows at least two YM slots
between consecutive YM strobes and at least thirteen after a rotating
register write. If a loop consumes an intro selection before its first
address strobe, replay must inherit the same selection. A trace must
end before the declared song cut.
[YM2612 write capture](../../../crates/top-opn2/src/lib.rs)

Project absolute song-relative times onto the 44,100 Hz sample grid
before taking differences. Round to the nearest sample, with exact
halves going to the later sample. For an integer reference
tick rate `R` and time `t`, use
`sample(t) = (2 * t * 44100 + R) div (2 * R)` with checked or wide
intermediates. Preserve event order when times coalesce. Encode the
difference between projected positions as waits. Use the same rule for
the loop start and end. Reject loops that round to zero samples. Raw
strobe timing and player-specific PCM remain outside L1.

## VGM 1.71 subset

Use the `Vgm ` signature, little-endian integers and BCD version
`0x00000171`. Set the EOF, data, optional GD3 and optional loop offsets
relative to their respective fields. Set clocks in Hz and PSG feedback,
shift width and flags for the exported chip profile. Zero unused fields.
The wait clock is always 44,100 Hz. Encode waits using `61` (16-bit
count), `70`–`7F` (1–16 samples), or `62`/`63` when the count is
exactly 735/882. End the command stream with `66`. [VGM header and commands][vgm]

| Target chip | Clock field (hex) | Commands and data |
|---|---|---|
| PSG (MD, SMS, GG, SG-1000) | `0C` | `50` byte write. GG also uses `4F` for its stereo mask. |
| YM2612 (MD) | `2C` | `52`/`53` register writes, including direct DAC register `2A`. |
| YM2413 (SMS-FM) | `10` | `51` register write. |
| RF5C164 (Mega CD, M14-13) | `6C` | `B1` register write, `C2` addressed byte write, `C1` direct RAM **block type**. |
| PWM (32X, M14-13) | `70` | `B2` packs the register nibble and the high data nibble, followed by the low data byte. |
| YM2610 (Neo Geo CD, M14-14) | `4C` | `58`/`59` register writes, `82` ADPCM-A image block. Use the non-B clock flag and omit ADPCM-B. |
| Game Boy DMG (`gb`, #802) | `80` | `B3` register write (`aa = offset - 0x10` for `$FF10–$FF3F`). Header is `0x84` bytes (`0x34` data offset `0x50`) with clock `4,194,304` Hz. |

The MD writer encodes each DAC byte as `52 2A dd` at its projected
position. An ordinary wait carries the elapsed time. This preserves
the DAC bytes and their order without a separate bank or playback
cursor across loops. The unexpanded MD subset emits no data blocks or
stream commands. Game Gear starts with a stereo mask of $FF.

Mega CD uses an RF5C164 clock of 12.5 MHz. Consecutive addressed wave
loads at the same projected sample may share a type C1 data block.
A standalone addressed load uses command C2. Command C1 belongs to
RF5C68. Data blocks never combine writes across the loop marker.
The 32X clock is the rounded SH-2 rate of the selected MD region.
[VGM header and commands][vgm]

The Neo Geo CD header occupies 80 bytes (`0x50`, so the data offset field
at `0x34` is `0x1C`). The YM2610 clock is `8,056,000` Hz at `0x4C` with
bit 31 clear (the non-B clock); the PSG clock at `0x0C`, the YM2413 clock
at `0x10` and the PSG/YM2612 fields at `0x28`–`0x30` stay zero. When the
song packs ADPCM-A samples, a `67 66 82` data block carrying the image
size, a zero start offset and the PCM RAM image precedes the command
stream and the recorded loop offset. Register writes use `58` (bank A)
and `59` (bank B); ADPCM-B registers have no `58`/`59` representation and
are rejected. GD3 reports the system as `SNK Neo Geo CD` / `ネオジオCD`.

The unexpanded MD header occupies 64 bytes; this paragraph applies only
to that subset. Expansion VGMs are larger: the Mega CD header occupies
`0x70` bytes, the 32X header `0x74` bytes, the Neo Geo CD header
`0x50` bytes (see above), and the Game Boy DMG header `0x84` bytes
(`4,194,304` Hz at `0x80`, GD3 system `Nintendo Game Boy`, writes emitted
as `B3 aa dd` where `aa = reg - 0x10`). Set both chip clocks
from the profile, using the nearest integer to MCLK divided by 15 for PSG
and by 7 for YM2612.

| Profile | Sega PSG (Hz) | YM2612 (Hz) |
|---|---:|---:|
| NTSC | 3,579,545 | 7,670,454 |
| PAL | 3,546,895 | 7,600,489 |

Set PSG feedback to `0x0009`, shift width to 16, and flags to `0x06`
(bits 1 and 2, the output polarity flag and mono selection). Use the
Sega zero-period rule, the normal divider and XOR noise feedback.
Leave the playback rate override at zero because waits already carry
the profile's timing.

A data block is `67 66`, the type byte, a 32-bit payload length and
the payload. An ADPCM-A image payload carries image size and start
offset before the sample bytes. A direct RF5C164 RAM payload starts
with a 16-bit destination. Later system cuts qualify addressed loads
and any stream commands they need. [VGM data blocks][vgm]

Total samples at `0x18` equal the projected end position. For a loop,
`0x1C` points to the command boundary at the projected loop start,
before the first loop command, and `0x20` counts the waits from there
to end. Preserve the boundary even when commands on opposite sides have
the same projected sample time. Zero both fields for a non-looping
export. [VGM loop fields][vgm]

The MD writer emits a GD3 1.00 tag with eleven NUL-terminated UTF-16LE
strings. The track is the exported subsong. Metadata comes from optional
string keys under `[ext.metadata]` in the song file.

| GD3 fields in order | Source |
|---|---|
| Track, English / Japanese | `title` / `title_ja` |
| Game, English / Japanese | `game` / `game_ja` |
| System, English / Japanese | `Sega Mega Drive / Genesis` / `セガ メガドライブ` |
| Author, English / Japanese | `author` / `author_ja` |
| Release date | `date` |
| Tag creator | `creator` |
| Notes | `notes` followed by the render profile and engine |

Absent keys supply empty strings. Recognized keys with non-string values
or embedded NULs produce an error. For notes, the writer appends a newline
after any supplied text, then writes `render_profile=<profile-id>` and
`engine=<version>` on separate lines. VGZ is gzip compression of the VGM
byte stream. [VGM header and compression][vgm], [GD3 specification][gd3]

```text
top-music export song.topsong --vgm out.vgm [--subsong N]
top-music export song.topsong --vgz out.vgz [--subsong N]
```

The subsong index is zero-based and defaults to zero. The CLI writes a
same-directory temporary file and renames it over the destination.

### 8-bit headers and projection

SMS, GG and SG-1000 use 3,579,545 Hz except PAL SMS at 3,546,895 Hz.
SMS-FM sets the YM2413 clock to the PSG clock. SMS uses feedback `0009`,
width 16 and flags `06`. GG clears the mono bit, giving flags `02`. For
the discrete SN76489AN on SG-1000, the VGM representation uses feedback
`0003`, width 15 and flags `05`. These are the values the VGM
specification lists for the same part in the Sega Computer 3000H, and
they match the 15-stage LFSR with 0/1 white taps in `top-psg`. The rig
uses the modeled board chip and its PCM feed.
[VGM header specification][vgm]

The exporter projects each YM2413 address/data pair to the data strobe
and checks its bus waits, including the loop boundary. The compiler
enables both Japanese SMS sources with a single board control value,
which has no VGM opcode. Other FM routing changes are rejected because
the format cannot encode those effects.

## L1 acceptance

Decode VGM and inflated VGZ and compare ordered projected operations,
normalized sample loads, clocks and flags, total and loop sample counts,
the loop command boundary and GD3 metadata. Cover coalescing timestamps,
loop and end quantization, and unsupported traces with authored fixtures.

[vgm]: https://raw.githubusercontent.com/vgmrips/vgmplay-legacy/master/VGMPlay/vgmspec171.txt
[gd3]: https://vgmrips.net/wiki/GD3_Specification
