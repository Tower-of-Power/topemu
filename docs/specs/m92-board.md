<!-- SPDX-License-Identifier: MPL-2.0 -->
# Irem M92 on the Mega EverDrive PRO · R-Type Leo V27

## Scope and evidence

Board byte 0 only. This is the machine behind the [bank 26 window](m92-live.md).
The [V33 spec](m92-v33.md) covers the processor. The diagram below describes
the private guest board. The outer 68000 and SH-2s see the PRO interface.

    PSRAM snapshot ── program ── V33 ── memory, I/O, interrupt controller
                   └─ graphics ── playfields and sprites ── 320 × 240 picture
    PRO pad/DIP latches ── input ports       sound command ── PRO sound ring

The cartridge reference is the live device in the pinned ares fork. Its
standalone M92 adapter reuses a specific FBNeo revision. Treat those two
as **one source**, not independent corroboration. MAME describes an arcade
board, which differs from this cartridge. A section marked single-source
describes reference behaviour only. Nothing here is measured on a physical
FPGA. All addresses, port IDs, bit masks, vector bytes and sizes prefixed by
`0x` or in code type are hexadecimal unless labelled otherwise.

Pinned sources and citation keys:

- [A · MicroNut99/ares_android, cd32x-v1.17](https://github.com/MicroNut99/ares_android/tree/594e0053ca42d5e074287369cd6116413c15975e/tools/m92host):
  **A** = `m92host.cpp`, **B** = `m92h_block.inc`, **P** = `patch_m92.py`.
  `fetch_fbneo.sh:2–9` pins the dependency below.
- [F · FinalBurn Neo](https://github.com/finalburnneo/FBNeo/blob/75aa6e9abf1cf4d8a4c2a4fce45fddd8c6a3c32d/src/burn/drv/irem/d_m92.cpp):
  **F** = `src/burn/drv/irem/d_m92.cpp`, **I** =
  [src/burn/devices/pic8259.cpp](https://github.com/finalburnneo/FBNeo/blob/75aa6e9abf1cf4d8a4c2a4fce45fddd8c6a3c32d/src/burn/devices/pic8259.cpp).
- [M · MAME 0.285](https://github.com/mamedev/mame/tree/f379cd060ac3b2bd567ebbd0957aed059d6895ff/src/mame/irem):
  **M** = `m92.cpp`, **V** = `m92_v.cpp`.

Research provenance: the research agent inspected A/B/P, F/I, M/V and the
NEC CPU references. It supplied only behavioural documentation. No game,
BIOS or extracted data was used.

## Staging and bit wiring

**Single-source, A:35–70,80–93, F:1649–1677,1735–1769,1849–1850,2753–2797.**
At successful arm the console has staged at least `B80000` bytes in bus order.
The effective wiring below folds the SDRAM rearrangement and graphics ROM
plane layout together. There is no separate sound program or GA20 data in
this cartridge. No external arcade set is needed.

| Consumer | First pair of lanes | Second pair of lanes | Bytes per pair used by Leo |
|---|---:|---:|---:|
| V33 program | `100000` | `800000` | `60000` |
| Object graphics | `180000` | `880000` | `200000` |
| Playfield graphics | `380000` | `A80000` | `100000` |

- A group of four V33 bytes comprises two bytes from each pair. The first
  group reads the staged offsets `100001, 100000, 800001, 800000` in that
  order. Each subsequent group advances both pairs by two bytes. No
  transformation of opcodes follows. **Consensus** on the resulting program
  layout and clear V33 opcodes: F:1735–1744,1794–1837,2753–2757,2784–2797,
  M:1038–1042,1783–1792. The decryption table belongs to the absent V35.
- For either graphics region the bitplanes in increasing pen weight are
  the odd byte then the even byte of pair one, then the odd byte then the
  even byte of pair two. A row of eight pixels takes one such group,
  high bit on the left. A playfield tile has eight consecutive rows, 16
  bytes per pair, 65,536 tiles. A sprite tile has sixteen rows of sixteen
  pixels, 64 bytes per pair, 32,768 tiles. In staged order each sprite
  row holds the left group then the right group before the next row.
  For example the last plane of the right half of object tile zero, row
  one, is at `880006`. These offsets already account for the sprite address
  permutation. Applying another permutation here scrambles the picture.

## Memory and reset

**Consensus** for the common ranges (F:1794–1837, M:287–310,917–920).
The V33 uses little-endian words in its normal 20-bit space. The cartridge
reference chooses the following mappings where the sources differ.

| Byte range | Guest access |
|---|---|
| `00000–BFFFF` | Fixed program, read and execute. No bank register on Leo. |
| `C0000–CFFFF` | Read-only mirror of the first 64 KiB of program. |
| `D0000–DFFFF` | Playfield and scroll RAM, independent of work RAM. |
| `E0000–EFFFF` | Work RAM. The PRO peek/poke interface targets these same bytes (A:106–107, B:35). |
| `F0000–F3FFF` | Reference-only 8 KiB byte store on even addresses. Odd reads return `FF`, odd writes have no effect. |
| `F8000–F87FF` | Read/write staging object RAM. |
| `F8800–F8FFF` | Read/write palette window. |
| `F9000–F900F` | Object DMA controls, write only. |
| `F9800–F9801` | Video control, write only. |
| `FF800–FFFFF` | Program mirror starting at `7F800`. Reset at `FFFF0` therefore uses program `7FFF0`. |

**Single-source choices.** F:1319–1385,1484–1489,1691–1722,1771–1787,
1825–1831,2784–2797 supplies zero on remaining unmapped reads and discards
unmapped writes. The even-byte store starts zeroed and survives a soft
reset. M:293–294,322–327 limits the last mirror to 16 bytes and gives only
a different board the EEPROM mapping. Do not infer a physical EEPROM on
Leo or persist that store as an arcade save.

**Single-source, F:42–49,1607–1642,1691–1726,1780–1794, B:17–22.**
Cold start has zeroed buffers, extent, list count and raster compare
(scanline zero), with playfield enable latches inactive until configured.
Reset clears object staging and buffered RAM, playfield and work RAM,
palette RAM, controls and sound latches. Object transfer is idle and ready.
The PIC resets before the sound interface raises line 3 with status zero.
Do not infer a silicon warm-reset value from the lifetime of a reference
library's cached rendering state.

## Ports, inputs and sound

**Single-source for cartridge wiring** (B:3–35, P:1–33,
F:1387–1416,1449–1497,1536–1538,2115–2140).
M:340–355 corroborates the main arcade I/O addresses.

| Port | Read | Write |
|---|---|---|
| `00,01` | Player 1, player 2 | Only `00` emits a sound command |
| `02` | Start, coin and sprite readiness | No cart-visible counter |
| `03,04,05` | Complement of DIP bytes high, low, middle respectively | Ignored |
| `06,07` | Unconnected players, `FF` | Ignored |
| `08,09` | Sound status low, high. Either drops IR3. High byte is zero. | Ignored |
| `40,42` | PIC command/data | PIC command/data |
| `80–9F` | Zero | Video controls |
| Others | Zero | Ignored, including `20` and `C0–C1` on this kit |

Player latches are active high. Bits 0–3 are right, left, down, up. Cancel
each pair of simultaneous opposites. On the V33 port the same directions
occupy bits 0–3, bits 4 and 5 read high, and latch buttons 1 and 2 (bits
4 and 5) reach bits 7 and 6. Directions and buttons are active low on read.
Latch bits 10 and 11 are start and coin. Port `02` has active-low starts
for players 1 and 2 at bits 0 and 1, then their active-low coins at bits
2 and 3. Bits 4–6 read high. Bit 7 is high when sprite transfer is ready.

Every output byte at `00` enters the ordered sound log, including repeats.
Only `20` schedules a response. After reset the first such output requests
`00`, the next `13`, then repeat. A later `20` replaces a pending reply,
advancing the alternation and restarting the delay. After 61 slice ends
including the issuing slice, publish the low status byte and assert IR3.
There is no sound CPU stepping here. The PRO window drains the log into
its ring. [Window contract](m92-live.md), A:75–105, B:3–22, P:1–33.

## Interrupt controller and frame schedule

**Single-source for exact controller semantics**, I:114–217,275–464,
526–552, F:1405–1410,1491–1497,1798–1801. The board has one PIC.
Its odd-byte ports `41` and `43` return zero and ignore writes.

- Reset in ready, edge-triggered x86 mode. Mask, request, in-service,
  physical lines, vector base and priority origin all start at zero.
  Auto-EOI is off. Command reads initially select requests.
- A command with bit 4 set begins initialization, clears mask/request/
  service state and suppresses interrupt output. Bit 3 selects level
  mode, bit 1 selects single, bit 0 requests ICW4. Physical input levels
  remain distinct from the cleared requests. Subsequent data writes set
  the vector base (upper five bits), consume a slave map only in cascade
  mode, then optionally set ICW4 (bit 0 x86, bit 1 automatic EOI).
  In ready state data reads/writes access the interrupt mask, one inhibits.
- A rising input records a request. In level mode an asserted input can
  request again. Lowering a line also drops its request in this reference,
  even in edge mode. Scan cyclically from the priority origin (IR0 first),
  stopping at the first in-service input. The first unmasked pending line
  before that point can interrupt. Acknowledge returns base plus line,
  clears an edge request and records service unless auto-EOI. A spurious
  acknowledge returns base plus seven.
- Commands `0A` and `0B` select request and unmasked in-service reads
  respectively. Polling (`0C`) returns zero or acknowledges a pending
  line and returns `80` plus its number. `20` ends the highest priority
  service and `60+n` ends service n. `C0+n` starts priority after n.
  `E0+n` combines the latter two if n was in service. Reference `A0`
  increments the priority origin on a successful nonspecific EOI.
  `00` resets the origin and `80` advances it.

**Consensus** on a nominal 9 MHz V33 and 320 × 240 image, F:2191–2206,
2800–2808, M:917–938. **Single-source** scheduling profile for V27:
A:13–15, F:2142–2212, P:23–33, B:5–15. A frame requests 256 scanlines
of eight slices each. The reference budgets 73 CPU clocks per slice
(integer division of 150,000 by 2,048). Executing whole instructions can
overshoot. Do not equate this nominal slice count to measured CPU cycles.
After each CPU slice, perform the following scanline actions only at the
eighth slice, then advance the sound reply delay on every slice.

1. Complete requested sprite DMA, mark ready, assert IR1.
2. On compare, preserve playfield lines through the current visible line
   inclusive before asserting IR2. The visible interval is lines 8–247.
3. At line 248 finish remaining playfield lines, compose sprites and
   resolve the palette, then assert IR0. All other line ends lower IR0.

M:232–249,928–938 and V:82–138,287–288 model 262 total lines, a
pixel-clock-dependent DMA interval, a nine-bit raster comparator and a
one-line IR2 pulse. The cartridge reference retains IR2 until a high-byte
compare write and uses the full written word minus 128. These differences
need trace comparison before making claims about physical hardware.

## Video registers and composition

### Playfields

**Consensus** on page selection, tile attributes and geometry
(F:1418–1440,1499–1534,1993–2058, V:209–226,260–289,304–330).
**Single-source** for byte write side effects, offsets and priority in
the cartridge view (F:70,1630–1641,1849–1850,1993–2077,2784–2797).

- Number layers from zero at the front to two at the back. Their scroll
  port pairs begin at `80`, `88`, `90`. The first word is vertical scroll
  and the word four bytes later is horizontal scroll. Both take effect
  on either byte write. Only the low bytes at `98`, `9A`, `9C` configure
  the maps. Bits 0–1 select a `4000`-byte page in video RAM. Bit 2 selects
  128 columns instead of 64. Bit 4 disables the layer. Bit 6 selects row
  scroll. Writing `9E` stages the raster low byte. Writing `9F` commits
  the comparator described above and lowers IR2.
- Visible coordinates start at the upper left. Add 136 pixels and vertical
  scroll to Y, modulo 512. The resulting row selects a little-endian word
  from the table at byte offset `F400`, `F800` or `FC00` respectively when
  row scroll replaces ordinary horizontal scroll. Add that scroll to X,
  plus 80, 78 or 76 pixels respectively, plus another 256 pixels in wide
  mode. Wrap X at the map width in pixels.
- Each of 64 tile rows contains consecutive pairs of words, code first.
  Attribute bits 0–6 select a group of 16 colours. Bits 9 and 10 reverse X
  and Y. Bit 15 extends the tile number beyond the 16 lines available on
  Leo and therefore does not change the tile.
- Draw from back to front. The bottom playfield is opaque, or supplies
  palette index zero if disabled. Pen zero is transparent on the other
  layers. Every nonzero pen marks foreground priority if attribute bit 8
  is set. Bit 7 alone marks pens 8–15. A later tile can change the colour
  without removing an earlier priority mark.

### Objects

**Single-source** for DMA and priorities (F:1351–1369,1895–1991,2142–2150).
**Consensus** on dimensions and addressing within an object
(F:1849–1850,1953–1987, V:367–403).

- A write to `F9004` selects 256 entries unless the byte is eight.
  In that mode the count is the negation of the extent word at `F9000`
  modulo 256. Zero extent then selects an empty list. A write to `F9008`
  clears ready and lowers IR1. At the end of that scanline the entire
  `800`-byte staging area transfers into the display buffer independently
  of the list count. Completion sets ready and raises IR1.
- Each entry has four little-endian words. The first carries Y in bits
  0–8, the exponents for tile height and width in bits 9–10 and 11–12
  respectively, and sorting priority in bits 13–15. Each dimension is
  one, two, four or eight tiles. Advance by the width in entries. The
  remaining words give the base tile, attributes and nine-bit X.
- Subtract 96 pixels from X and wrap each column horizontally modulo
  512, including any pixels crossing the left edge. For the top edge of
  the bottom tile subtract Y from 368, wrap modulo 512, then subtract
  eight. Higher rows step upward by 16 pixels. Clip vertically to the
  picture. Without flips the top left tile has the base code. Codes
  increase down each column, with a stride of eight between columns,
  modulo 32,768. Attribute bits 8 and 9 flip the whole object in X and Y.
- Test lower priority numbers first and break ties in ascending RAM order.
  Attribute bits 0–6 select a group of 16 colours. Pen zero has no effect.
  The first nonzero object pen claims that pixel even if a playfield
  priority mark hides it. Attribute bit 7 bypasses that playfield mark.

### Colour

**Single-source** for Leo (F:1297–1308,1319–1343,1371–1380,1707–1714,
1785–1786,2079–2093,2162–2173,2793–2796). Palette writes change readback
immediately. The odd byte commits a colour. Red occupies the low five
bits followed by green and blue, with the most significant bit unused.
The reference expands each channel to eight bits by repeating its top
three bits, then keeps only the original five in the PRO picture
(A:33,75–86,96–104). The palette has no bank switching in this profile.
Indices `400–7FF` remain black. At line 248 resolve the entire indexed
picture through the palette, including lines captured at earlier raster
events. Bit 7 at `F9800` forces black regardless of palette entry zero.

For physical timing and out-of-range map questions see
[U-0964](../unknowns/U-0964-m92-board.md).

## Standalone verification

**Observed in software** on macOS arm64 at `6bc5461`, before the later
V33 timing changes. The test used the hash-verified [V27 kit](m92-live.md)
with DIP zero and ran 3,600 frames per case without a board error.
With no inputs, the first nonzero picture appeared at zero-based frame
233. There were 2,614 distinct picture hashes and three sound commands.
With P1 coin (bit 11) on frames 900–905 and Start (bit 10) on frames
960–965 inclusive, there were 2,796 distinct hashes and 64 commands.
Visual inspection confirmed one credit, the Start prompt and gameplay
with the ship, enemies and HUD. These observations cover the isolated
board only. They do not establish pixel parity, audio playback, 32X
integration or physical timing.
