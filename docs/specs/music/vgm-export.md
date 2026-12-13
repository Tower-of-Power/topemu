<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — VGM and VGZ export

- Status: M14-0 design. M14-9 implements and qualifies the MD subset.
  Additional targets follow their system cuts.
- Authority: [ADR-0018 D5](../../adr/0018-music-editor.md#d5--exactness-boundaries)
- Format reference: [public VGM 1.71 specification][vgm]

## Logical projection

Walk the EventLog in `(time, seq)` order. Resolve a YM data strobe against
the effective selected register and emit `(chip, bank, register, value)`
at the data strobe time. Omit isolated address selects whose only effect
is to select a register. Preserve PSG input bytes and applicable stereo
routing commands. Normalize supported sample loads to chip, address or
bank, payload and logical load time. Diagnose traces with latch effects
or device behaviour the projection cannot express.

Project absolute song-relative times onto the 44,100 Hz sample grid
before taking differences. The draft integer rule for M14-9 is nearest
sample, exact halves toward the later sample. For an integer reference
tick rate `R` and time `t`, use
`sample(t) = (2 * t * 44100 + R) div (2 * R)` with checked or wide
intermediates. Preserve event order when times coalesce. Encode the
difference between projected positions as waits. Use the same rule for
the loop start and end. Raw strobe timing and player-specific PCM remain
outside L1.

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
| Sega PSG (MD and later SMS/GG/SG-1000) | `0C` | `50` byte write. GG also uses `4F` stereo mask in M14-12. |
| YM2612 (MD) | `2C` | `52`/`53` register writes, including direct DAC register `2A`. VGM also represents DAC via bank `00`, cursor seek `E0` and `80`–`8F` byte-and-wait commands. M14-9 qualifies the chosen encoding. |
| YM2413 (SMS, M14-12) | `10` | `51` register write. |
| RF5C164 (Mega CD, M14-13) | `6C` | `B1` register write, `C2` addressed byte write, `C1` direct RAM **block type**. |
| PWM (32X, M14-13) | `70` | `B2` packs the register nibble and the high data nibble, followed by the low data byte. |
| YM2610 (Neo Geo CD, M14-14) | `4C` | `58`/`59` register writes, `82` ADPCM-A image block. Use the non-B clock flag and omit ADPCM-B. |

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

GD3 carries available song metadata in the standard field order and
encoding. Point the header's GD3 offset to the tag, or leave it zero
when absent. VGZ is gzip compression of the VGM byte stream.
[VGM header and compression][vgm], [GD3 specification][gd3]

## L1 acceptance

Decode VGM and inflated VGZ and compare ordered projected operations,
normalized sample loads, clocks and flags, total and loop sample counts,
the loop command boundary and GD3 metadata. Cover coalescing timestamps,
loop and end quantization, and unsupported traces with authored fixtures.

[vgm]: https://raw.githubusercontent.com/vgmrips/vgmplay-legacy/master/VGMPlay/vgmspec171.txt
[gd3]: https://vgmrips.net/wiki/GD3_Specification
