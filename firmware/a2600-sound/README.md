<!-- SPDX-License-Identifier: 0BSD -->
# TopSound for the Atari 2600

The player in `player.s` runs a compiled TIA subsong on a 2600 cartridge.
It keeps the picture blank, drives VSYNC and writes one audio register on
each of six scanlines of every field. Assemble it with cc65:

```sh
bash firmware/a2600-sound/build-runtime.sh /path/to/output
```

The script writes `a2600-player.bin` (240 bytes for `$F000`) and checks it
against `runtime.sha256`. TopEmu embeds the same bytes in
`crates/top-music/src/rom/a2600_player.rs`. Regenerate that file after you
change `player.s`. The `player_matches_source` test compares them when cc65
is installed.

## Cartridge layout

Every bank is 4 KiB and holds the same player, so the CPU can cross a bank
switch between two instructions.

| Offset | Contents |
|---|---|
| `$000` | player, padded with NOP to `$0F0` |
| `$0F0` | stream address (little endian), hot spot offset of bank 0, pad pairs |
| `$100` | bank 0: this licence, then the stream. Other banks: the stream |
| `$FF4`–`$FFB` | bank hot spots, which the mapper decodes |
| `$FFC` | reset and interrupt vectors, `$F000` |

One bank has no hot spot. Two banks use F8, three or four use F6 and up to
eight use F4. A hot spot offset counts from `$FFF4`, so bank n of an F8
cartridge is offset 4 + n. The pad pairs byte is half the field's scanlines
minus five: 126 for NTSC (262 lines) and 151 for PAL (312 lines).

## Stream

One record starts every field.

| First byte | Meaning |
|---|---|
| `$00`–`$06` | that many `(index, value)` pairs. The index is the offset from AUDC0: AUDC0, AUDC1, AUDF0, AUDF1, AUDV0, AUDV1 |
| `$80 + k` | `k` idle fields, 1 to 125 |
| `$FE h l H` | jump: read hot spot `$FFF4 + h`, then continue at `$Hl`. No field of its own, never twice in a row |
| `$FF` | stop: idle fields forever |

## Timing

Field line 0 starts at the WSYNC that ends the boot code, which is scanline
2 after power-on. VSYNC is on for lines 0 to 2. Slot k writes in line 4 + k,
as the first instruction after a WSYNC release. A `STA zp,X` completes in
CPU cycle 4, and the TIA applies the write at colour clock 12 of the line.
Fields repeat every 262 (NTSC) or 312 (PAL) lines.

The player needs no RAM beyond `$80`–`$85` and `$90`, no interrupts and no
stack.
