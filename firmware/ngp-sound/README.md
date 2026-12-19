<!-- SPDX-License-Identifier: 0BSD -->
# Neo Geo Pocket sound player

`player.s` is the 0BSD Z80 program the music export copies to shared RAM at
`$0000` while the sound CPU is held. The main CPU then writes `$55` to `$B9`.

The player walks a stream that follows the program in the same RAM. Each
record is one driver field, except a jump or a stop:

| First byte | Meaning |
|---|---|
| `$FF` | Stop. The player halts. |
| `$FE`, offset low, offset high | Add the little-endian offset to the stream base and continue. |
| `$81`–`$FD` | Wait that many fields (low 7 bits, 1–125) and read the next record. |
| `1`–`96` | That many `(tag, value)` pairs, then the next record. |

A tag selects the write:

| Tag | Write |
|---|---|
| 0 | Z80 `$4000`, T6W28 right |
| 1 | Z80 `$4001`, T6W28 left |
| 2 | Ask the main CPU to write the value to `$A2` (right DAC) |
| 3 | Ask the main CPU to write the value to `$A3` (left DAC) |
| 4 | Ask the main CPU to write the value to `$B8` (`$55` PSG, `$AA` DAC) |

Tags 2–4 store the tag at `$0FE0` and the value at `$0FE1`, then write
`$C000` so INT5 is raised. The image ends at or before `$0FE0`. Those two
bytes and the stack above them are not part of the stream.

`ld hl` immediates of `$EEEE` in the assembled bytes are the stream base.
The packer replaces both of them with the address of the stream in the image.

The wait between records is a fixed pad. It is not locked to the 204,968-tick
driver field. This program is not qualified against the board in this cut.
