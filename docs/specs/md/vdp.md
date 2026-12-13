<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — md / 315-5313: VDP

Behaviour spec written under the two-stage clean-room pipeline
(`docs/process/CLEAN-ROOM.md`): this document describes what the hardware
does, with evidence. It contains no pasted source code and no line-by-line
transliteration of another implementation. Implementation work reads this
spec (and its tests), not the reference sources cited here.

- System / chip: `md` / `top-md-vdp` (Yamaha YM7101 / Sega 315-5313, and the VDP inside later integrated ASICs)
- Status: draft, amended 2026-12-07 for plane-size aliases and the debug-register subset (reference 364), revised 2026-11-29 against `docs/research/reviews/spec-vdp-review-muse.md`, 2026-11-30 for the implementation questions of prior discussion and reference 164 (VDP-Q, with a die-model simulation), and 2026-12-04 for the VDP video DAC output levels (`U-0106` / frontend Q46; see [Revision history](#revision-history))

The part number programmers meet is the 315-5313. Early boards use the Yamaha YM7101, which is the same VDP die family. Later boards fold that VDP into FC1004, FF1004, Toshiba T9N13BF / TC6158AF, FJ3002 or FQ8007. Unless a row below says otherwise, the behaviour is the discrete 315-5313 / YM7101 behaviour. Revision deltas are in [Revisions](#revisions) and are mostly unsettled (`U-0003`, `U-0004`).

Pixel coordinates in this spec: display X = 0 is the first active pixel of the line, increasing to the right. In both H40 and H32 that pixel leaves the DAC while internal H reads `0x01A`, so display X = (internal H at the DAC) − `0x01A` across the left border, the picture and the right border (see [Horizontal sections](#horizontal-sections)). A slot's internal H is the count at which its memory access starts, which is not the same thing: a CRAM write made in a slot that starts at internal H `h` reaches the DAC at `h + 2`. Display Y = 0 is the first active line, increasing downward. Internal H and V counters are the 9-bit counters inside the VDP. The values a 68000 read of `$C00008` returns are the external 8-bit counters defined below.

## Behaviour

### Clocks

| quantity | value | confidence |
|---|---|---|
| NTSC master clock | 53 693 175 Hz | `consensus` (every cycle-accurate core; the integer BlastEm, ares and Exodus all schedule against) |
| PAL master clock | 53 203 424 Hz | `consensus` |
| 68000 clock | master / 7 | `official` (Genesis Software Manual, system timing) and `consensus` |
| Z80 clock | master / 15 | `consensus` |
| One H32 pixel | 10 master clocks | `hw-measured` (Exodus logic-analyser tables, 2012-11-02/03) |
| One H40 pixel, outside the stretched horizontal sync | 8 master clocks | `hw-measured` (same Exodus tables) |
| Normal line length, H32, and H40 with register `$0C` bits 7 and 0 both set | 3420 master clocks | `hw-measured` (Kabuto; Exodus totals) |
| H40 pixels in that line | 420 | `hw-measured` (Exodus) |
| H32 pixels in that line | 342 | `hw-measured` (Exodus) |
| Memory slots in an H40 line | 210 | `hw-measured` (Kabuto) |
| Memory slots in an H32 line | 171 | `hw-measured` (Kabuto) |
| One memory slot | 2 pixels | `hw-measured` (Kabuto: one access every 2 VDP cycles; a cycle there is a pixel) |

Fast clock-select combinations, measured by Kabuto on a scope (`hw-measured`, single author):

| `$0C` bit 7 | `$0C` bit 0 | name | pixel clock | master clocks per line |
|---|---|---|---|---|
| 1 | 1 | H40 | 8 master clocks per pixel, stretched for 32 pixel-clocks in horizontal sync | 3420 |
| 0 | 1 | fast H40 | 8 master clocks per pixel, no stretch | 3360 |
| 1 | 0 | fast H32 | 8 master clocks per pixel | 2736 (Kabuto) or 2795 (Exodus EDCLK) |
| 0 | 0 | H32 | 10 master clocks per pixel | 3420 |

Fast H32 is the unsettled row. Kabuto measured `$0C` = `$80` as 2736 master clocks (342 pixels × 8) and wrote that, as far as he knew, this mode does not stretch in the borders the way normal H40 does. `hw-measured`, one author, and he marked the no-stretch claim as uncertain. Exodus's clock converter for RS0 set and RS1 clear, which is an H32 counter fed from the EDCLK pin, totals 2795 master clocks: sync subtotal 253, front-porch subtotal 206, `mclkTicksPerLine = 2795` (`exodus@08f388f77040:Devices/315-5313/S315-5313_Timing.cpp:1772`). On a Mega Drive, EDCLK is generated outside the VDP from HSYNC, and that circuit does not see RS1, which favours 2795 on a real board. A bare VDP with a fixed pixel clock can be 2736. No core schedules the line at either length except that Exodus converter. Carry both. The test ROM counts master clocks, or 68000 clocks, across one line with bit 7 set and bit 0 clear. Confidence: `single-source` for each length, `unknown` which one a Mega Drive produces.

The stretched H40 horizontal-sync region is 32 pixels long and does not cover active pixels. It starts 24 pixels after the right edge of the active picture (10 pixels after the last pixel the VDP actually rendered into the right border). Kabuto. Exodus breaks that same region into EDCLK divider runs whose master-clock costs sum with the rest of the line to 3420; the section table is under [Horizontal sections](#horizontal-sections).

A memory slot is the unit of VRAM, CRAM and VSRAM access. Rendering, refresh, the FIFO and DMA all consume these slots. They do not consume 68000 clock cycles directly. A 68000 access that finds the FIFO full or a read buffer empty is stalled until a later slot frees it (see [FIFO](#fifo)).

Vertical timing does not change the slot pattern. A PAL line and an NTSC line of the same horizontal mode are the same 3420 (or 3360 / 2736) master clocks. The frame differs only in how many lines are produced and in where the vertical counter jumps. Whether any *rate-dependent* divergence exists beyond that is `U-0015`.

### Address map

The VDP is on the 68000 bus. Byte order is the 68000's: a word write puts the high byte on D15–D8.

| CPU address | access | function |
|---|---|---|
| `$C00000`, `$C00002` | R/W word | Data port. The two addresses are the same port. |
| `$C00004`, `$C00006` | R word | Status register. |
| `$C00004`, `$C00006` | W word | Control port: register write, or one half of a command. |
| `$C00008` | R word | External HV counter, unless the latch is armed (see register `$00` bit 1). |
| `$C00011` | W byte | PSG (SN76489-compatible generator inside the VDP). Even addresses of this port do nothing. The PSG's tone, noise and envelope behaviour is not this spec. |
| `$C0001C` | W word; selector-15 read unresolved | Debug / test data port. Register-0 writes are specified below; selector-15 readback remains U-0003. See [Debug register](#debug-register). |
| `$C00018` | W word | Debug-register selector, bits 11–8; see [Debug register](#debug-register). A read is not selector read-back. |

The Genesis Software Manual marks `$C0000A`, `$C0000C` and `$C0000E` as prohibited. Accurate cores still treat `$C0000A` as the HV port. Treat the manual as `official` and the mirror as `consensus` of ares, BlastEm and Exodus; do not invent further mirrors.

Kabuto observed bus residue on word reads of `$C00018` / `$C0001C` in
his tested context (`hw-measured`), not a universal absence of debug readback.
The debug selector for those observations is not established here; they do
not settle selector-15 readback, which remains U-0003 (`Debug-doc` describes
it as readable, `single-source`). In the observed residue case, the 68000
has already prefetched the following instruction, so the read usually
returns that opcode; when the bus is delayed it returns `$FFFF` from the
pull-ups. The top 6 bits of a status read are the same kind of residue
(usually the top 6 bits of the prefetched opcode, otherwise 1s).

### Registers

A register write is a word store to the control port whose top two bits are `10`:

```
bit 15 14 | 13 | 12 11 10 9 8 | 7 6 5 4 3 2 1 0
    1  0  |  x |   register    |      data
```

Bit 13 is ignored. The register number is bits 12–8 (0–31). The data is bits 7–0. This write does **not** consume the second half of a pending command, and it does not set the command latch, but only when the latch is already clear. If the latch is set, the word is the second half of a command instead, whatever its top bits are. See [Command port](#command-port).

In Mode 5, all 24 registers below exist. In Mode 4 (and other non-Mode-5 modes) a write whose register number is greater than `$0A` is ignored. Values written to the Mode 5 registers *before* leaving Mode 5 are retained. ares `io.cpp` (mode check); Kabuto (retention). `consensus` on the `$0A` cutoff, `hw-measured` on retention.

Registers are write-only. Nothing in this spec defines a read-back.

Bits described as "write 0" are the bits programmer manuals tell software to leave clear. Where the bit has a known hardware effect, that effect is stated and the "write 0" advice is only the safe value.

#### `$00` — mode set 1

| bit | name | effect |
|---|---|---|
| 7 | — | No Mode 5 effect found. Write 0. |
| 6 | — | No Mode 5 effect found. Write 0. |
| 5 | LCB | 1: replace the leftmost 8 active pixels with the backdrop colour. |
| 4 | IE1 | 1: horizontal interrupt may be asserted. |
| 3 | — | No Mode 5 effect found. Write 0. |
| 2 | M4 | Legacy mode select. With register `$01` bit 2 clear, 1 selects SMS Mode 4 and 0 selects the older TMS9918-style modes. Ignored for rendering while Mode 5 is on. |
| 1 | M3 / HV latch | See below. |
| 0 | — | ares stores this as an overlay enable and never reads it. No Mode 5 effect is established. Write 0. `single-source` that the bit is even latched. |

Bit 1, rising edge (0 to 1): the external HV counter is copied into the latch. While the bit stays 1, the HV port returns the latch rather than the live counter. A pulse on the controller-port HL line (TH, active low) while the bit is 1 captures a new sample. This is the light-gun hook. The instant of the capture relative to the gun's photodiode is `U-0014`. The VDP-side rule (arm on the rising edge, recapture on HL) is Exodus hardware testing, `hw-measured`.

#### `$01` — mode set 2

| bit | name | effect |
|---|---|---|
| 7 | 128K | 1: 128 KiB VRAM address map. 0: 64 KiB map. See [128 KiB mode](#128-kib-mode). On a normal 64 KiB board, setting this does not add memory. |
| 6 | DISP | 1: display enabled. 0: display disabled. See [Display disabled](#display-disabled). |
| 5 | IE0 | 1: vertical interrupt may be asserted. |
| 4 | M1 / DMA | 1: setting command bit CD5 may start DMA. 0: CD5 is ignored and a DMA that is already running is not newly armed by a control write. |
| 3 | M2 / V30 | 0: 28-cell vertical picture (224 active lines). 1: 30-cell picture (240). The counter consequences differ by region; see [Vertical counter](#vertical-counter). |
| 2 | M5 | 1: Mega Drive Mode 5. 0: legacy modes. Software sets this before using the rest of the chip. |
| 1 | — | No Mode 5 effect found. Write 0. |
| 0 | — | No Mode 5 effect found. Write 0. |

#### `$02` — plane A nametable

Bits 5–3 are VRAM byte-address bits A15–A13. The table is `$2000`-aligned. Bit 6 is byte-address bit A16, and matters only in 128 KiB mode. Other bits: write 0.

#### `$03` — window nametable

Bits 5–1 are byte-address bits A15–A11. The table is `$800`-aligned. In H40, bit 1 (A11) must be written 0, so the table is `$1000`-aligned; the fetch hardware ignores that bit in H40. Bit 6 is A16 in 128 KiB mode.

The die model shows why: in H40, address bit A11 of a window fetch comes from the row counter, not from the register, because an H40 window row is 128 bytes. In H32 it comes from register bit 1. The layout is in [Planes and the window](#planes-and-the-window). Nuked-MD sim, gate equations read and pixel output (`hw-measured`, die analysis); BlastEm masks the base with `$F000`/`$F800`, ares drops the same bit (`consensus`).

#### `$04` — plane B nametable

Bits 2–0 are byte-address bits A15–A13 (`$2000`-aligned). Bit 3 is A16 in 128 KiB mode.

#### `$05` — sprite attribute table

Bits 6–0 are byte-address bits A15–A9 (`$200`-aligned). In H40 the least significant of those bits (A9) is ignored, so the table is `$400`-aligned. Bit 7 of the register is A16 and is decoded for the sprite cache even in 64 KiB mode: the cache compares the full address, including A16, against the write address. Kabuto, `hw-measured`.

#### `$06` — sprite pattern base

Bit 5 is the pattern-generator A16 in 128 KiB mode. In 64 KiB Mode 5 the register has no address effect. In legacy modes it is the SMS sprite-generator base. Other bits: write 0.

#### `$07` — backdrop

| bits | name | effect |
|---|---|---|
| 5–4 | palette | Backdrop palette, 0–3. |
| 3–0 | colour | Colour index inside that palette. |
| 7–6 | — | Write 0. |

The backdrop is a CRAM index, not "transparent". It is what remains after every opaque pixel test has failed. Index 0 of a palette is a real colour when selected as the backdrop; it is transparent only when it comes from a tile or a sprite.

#### `$08`, `$09`

Unused in Mode 5. Writes are accepted and ignored. In legacy modes these are the SMS horizontal and vertical scroll registers. Do not invent Mode 5 behaviour for them.

#### `$0A` — horizontal interrupt reload

All 8 bits are the reload value. See [Interrupts](#interrupts).

#### `$0B` — mode set 3

| bit | name | effect |
|---|---|---|
| 7–4 | — | Write 0. |
| 3 | IE2 | 1: external interrupt (level 2) may be asserted. |
| 2 | V scroll | 0: one vertical scroll value for the whole plane (VSRAM words 0 and 1). 1: a pair of values per 16-pixel column. |
| 1–0 | H scroll | `00` whole screen. `01` eight-line strips, then the pattern repeats (line index masked with 7). `10` one value per tile row (line index masked to a multiple of 8). `11` one value per line. |

#### `$0C` — mode set 4

| bit | name | effect |
|---|---|---|
| 7 | RS0 | Horizontal mode, paired with bit 0. See the clock table above. |
| 6 | VS | 1: drive the VSYNC pin. Used by the 32X and by video hardware; a bare Mega Drive writes 0. |
| 5 | HS | 1: drive the HSYNC pin. Same note. |
| 4 | EXT | 1: substitute external pixel-bus colour for the VDP's own colour on the digital video pins. This is the 32X mix hook. A bare Mega Drive writes 0. The 32X-side delay is `U-0051`, not this spec. |
| 3 | S/H | 1: shadow/highlight operator mode. |
| 2–1 | LSM1, LSM0 | `00` progressive. `01` interlace mode 1. `10` not a defined mode; treat as progressive unless a test says otherwise (`unknown`). `11` interlace mode 2 (double vertical resolution). |
| 0 | RS1 | Horizontal mode, paired with bit 7. |

Changing bit 7 switches the VDP between the two horizontal counter/clock sources. Kabuto measured that the switch itself can corrupt VRAM. `hw-measured`, single author.

#### `$0D` — horizontal scroll table

Bits 5–0 are byte-address bits A15–A10 (`$400`-aligned). That is the 64 KiB map, and it is what BlastEm fetches (`(register & 0x3F) << 10`) and what Genesis Plus GX stores (`(d << 10) & 0xFC00`). In 128 KiB mode, ares also takes bit 6 as scroll-table A16 (`data.bit(0,6) << 9` on a word address). BlastEm and Genesis Plus GX mask that bit off. The 64 KiB statement stays. Bit 6 as A16 is `single-source` (ares). See [128 KiB mode](#128-kib-mode).

#### `$0E` — pattern generator A16

| bit | effect |
|---|---|
| 0 | Plane A pattern base A16. |
| 4 | Plane B pattern base A16, and only if bit 0 is also set. |
| others | Write 0. |

Ignored for addressing in 64 KiB mode. ares. `single-source` for the "bit 4 requires bit 0" coupling; Kabuto confirms that pattern A16 is register-controlled in 128 KiB mode without stating the coupling.

#### `$0F` — auto-increment

Unsigned 8-bit byte increment added to the VRAM/CRAM/VSRAM address after every data-port access and after every DMA beat. The addition is modulo 2^17 on the 17-bit address (A16 is real in 128 KiB mode; in 64 KiB mode A16 still exists in the register and in the sprite-cache compare, but the DRAM ignores it).

#### `$10` — plane size

Bits 5–4 are the vertical size code, bits 1–0 the horizontal size code.

Sega's *Genesis Software Manual*, printed p. 16, §13 "SCROLL SIZE",
defines `00`/`01`/`11` as 32/64/128 cells and prohibits `10` (`official`).
That prohibition is programming advice, not a hardware exception. Both
scroll planes share the register; the window has its own layout.

**Evidence for prohibited settings.** `Plane-tests` below is TmEE's
2017-04-28 report explicitly testing all combinations. It corrects Kabuto's
earlier recollection about vertical `10`. Adopt its results as `single-source`:
the post does not identify a board or publish a named-hardware run log.
Do not label these expectations `hw-measured` or infer universality across
revisions. [U-0105](../../unknowns/U-0105-md-vdp-illegal-plane-size.md)
retains that qualification. The prior emulator disagreement is superseded
by this public test report; no emulator source was read for this amendment.

##### Plane-size address generation (Mode 5, 64 KiB)

Let `x`, `y` be **cell coordinates after scroll addition**, before wrapping;
they are not screen pixels or tile-pattern coordinates. Reduce signed values
by their low seven bits (e.g. −1 becomes 127). For interlace mode 2, obtain
the cell row after dividing the scrolled vertical pixel coordinate by 16;
otherwise divide by 8. This does not change pattern-row addressing.

The following is a mathematical restatement of `Plane-tests` and the base
register map, not source-derived pseudocode. `s` is log2 of the row stride in
entries, `X` and `Y` are masks on cell coordinates. Addresses are byte addresses.

```
column = x AND X
row = y AND Y
offset = 2 * ((row * 2^s) + column)
name_address = base OR offset
```

`base` is `(R02 AND $38) * $400` for A, `(R04 AND $07) * $2000`
for B. `offset` never exceeds `$1FFE`: A15–A13 stay from the base,
with no carry into the next table. An equivalent way to derive `Y` for
horizontal codes other than `10` is
`((VSZ * 32) OR 31) AND (4095 >> s)`. Horizontal `10` overrides
that derivation and sets `Y = 0`. Confidence: `official` for base bits
(manual, plane-base registers); `single-source` for prohibited aliases and
the 8 KiB truncation (`Plane-tests`, TmEE and Mask of Destiny, 2017-04-28).

| R10 | VSZ | HSZ | s | X | Y | Effective cells / row rule | Evidence |
|---|---|---|---:|---|---|---|---|
| `$00` | 00 | 00 | 5 | `$1F` | `$1F` | 32 × 32 | `official` |
| `$01` | 00 | 01 | 6 | `$3F` | `$1F` | 64 × 32 | `official` |
| `$02` | 00 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
| `$03` | 00 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `official` |
| `$10` | 01 | 00 | 5 | `$1F` | `$3F` | 32 × 64 | `official` |
| `$11` | 01 | 01 | 6 | `$3F` | `$3F` | 64 × 64 | `official` |
| `$12` | 01 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
| `$13` | 01 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |
| `$20` | 10 | 00 | 5 | `$1F` | `$5F` | 32 columns; non-contiguous rows | `single-source` |
| `$21` | 10 | 01 | 6 | `$3F` | `$1F` | 64 × 32 | `single-source` |
| `$22` | 10 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
| `$23` | 10 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |
| `$30` | 11 | 00 | 5 | `$1F` | `$7F` | 32 × 128 | `official` |
| `$31` | 11 | 01 | 6 | `$3F` | `$3F` | 64 × 64 | `single-source` |
| `$32` | 11 | 10 | 5 | `$1F` | `$00` | 32 × 1 | `single-source` |
| `$33` | 11 | 11 | 7 | `$7F` | `$1F` | 128 × 32 | `single-source` |

For `$20`, row identities through y = 0..127 are
`0..31, 0..31, 64..95, 64..95`; the period is 128, **not** 64.
For `$13`, `$31`, `$33`, high row bits are discarded rather than
addressing a 16/32 KiB table. Every HSZ `10` repeats row zero.
These are `single-source` consequences of `Plane-tests`.

Implementation policy: all 16 rows above are adopted, including in strict
mode; project policy permits `single-source` models with tagged tests.
No plane-size hack is needed within this scope. Do not retain
`RenderError::PlaneSize` just because Sega called a setting prohibited.
This amendment does **not** settle mid-fetch R10 changes, unused R10 bits
7–6/3–2, Mode 4 addressing, or the prohibited settings in 128 KiB mode.
Those extensions stay U-0105; do not silently extrapolate this table to them.

##### Plane-size implementer checklist and vectors

- Replace size validation with the table above in the existing A/B name-fetch
  path. Preserve the current memory-slot schedule and scroll calculations.
- Separate cell selection from within-cell pixel selection; repeating row
  zero does not freeze the tile's pixel row. Leave the window independent.
- Test A and B, H32 and H40, signed scroll wrap, and progressive/interlace-2
  cell conversion. Do not infer different plane sizes from display width.
- Session fault code 5 (`UnsupportedPlaneSize`, U-0105) remains for
  unsupported extended configurations. The adopted combinations use normal
  A/B name fetches in both normal and strict mode.
- Keep raw R10 and writer PC observable on the control-port trace.

For every row of the size table, with `base = $C000`, check `(0,0) → $C000`,
`(X,0) → $C000 + 2X`, `(X+1,0) → $C000`, and
`(X,Y) → $C000 + 2 * (Y * 2^s + X)`.
Do not use `Y+1` as a generic vertical period for the non-contiguous `$20` mask.
The following fixed vectors additionally distinguish the aliases. All
numbers in the address column are hexadecimal; coordinates are decimal.
Vectors are arithmetic derived from the table and inherit its confidence.

| R10 | base | (x,y) | Expected name address |
|---|---|---|---|
| `$00` | `$C000` | (35,35) | `$C0C6` |
| `$01` | `$C000` | (35,35) | `$C1C6` |
| `$02` | `$C000` | (35,35) | `$C006` |
| `$03` | `$C000` | (35,35) | `$C346` |
| `$10` | `$C000` | (35,35) | `$C8C6` |
| `$11` | `$C000` | (35,35) | `$D1C6` |
| `$12` | `$C000` | (35,35) | `$C006` |
| `$13` | `$C000` | (35,35) | `$C346` |
| `$20` | `$C000` | (35,35) | `$C0C6` |
| `$21` | `$C000` | (35,35) | `$C1C6` |
| `$22` | `$C000` | (35,35) | `$C006` |
| `$23` | `$C000` | (35,35) | `$C346` |
| `$30` | `$C000` | (35,35) | `$C8C6` |
| `$31` | `$C000` | (35,35) | `$D1C6` |
| `$32` | `$C000` | (35,35) | `$C006` |
| `$33` | `$C000` | (35,35) | `$C346` |
| `$20` | `$C000` | (0,31) / (0,32) / (0,63) | `$C7C0` / `$C000` / `$C7C0` |
| `$20` | `$C000` | (0,64) / (0,96) / (0,128) | `$D000` / `$D000` / `$C000` |
| `$21` | `$C000` | (0,64) | `$C000` |
| `$13`, `$23`, `$33` | `$C000` | (127,31) / (0,32) | `$DFFE` / `$C000` |
| `$31` | `$E000` | (63,63) / (0,64) | `$FFFE` / `$E000` |
| `$22` | `$C000` | (−1,127) | `$C03E` |
| `$30` | `$0000` | (31,127) / (32,128) | `$1FFE` / `$0000` |

#### `$11` — window X

| bit | effect |
|---|---|
| 7 | RIGT. 0: window occupies cells strictly to the left of the split. 1: window occupies cells at and to the right of the split. |
| 4–0 | WHP. Split in units of 16 pixels (two cells). |
| 6–5 | Write 0. |

#### `$12` — window Y

| bit | effect |
|---|---|
| 7 | DOWN. 0: window is above the split. 1: window is below the split. |
| 4–0 | WVP. Split in units of 8 lines (one cell row). In interlace mode 2 the unit is 8 counter lines, which is 16 displayed lines. |
| 6–5 | Write 0. |

Where the window is active it replaces plane A, not plane B. A pixel that fails the window test uses plane A's nametable.

**Exact test.** Let `c` be the two-cell column being fetched (0 to 19 in H40, 0 to 15 in H32; it is internal H bits 8–4 at the plane-A nametable slot) and `r` the cell row (internal V bits 7–3, in every interlace mode). Then:

- horizontal window: `(c ≥ WHP) == RIGT`, and never for the leftmost partial column (the column −1 fetch, which happens with internal H in `0x180`–`0x1FF`);
- vertical window: `(r < WVP) != DOWN`;
- the column is window if **either** test is true. The vertical test therefore wins: a line inside the vertical window is window across its whole width, whatever `$11` says.

Consequences: WHP = 0 with RIGT = 0 gives no horizontal window. WHP = 0 with RIGT = 1 gives a full-width window. A WHP past the screen width (above 19 in H40, above 15 in H32) gives a full-width window with RIGT = 0 and no horizontal window with RIGT = 1. The same three readings hold for WVP against 28 or 30 rows.

**Latch.** `$11` and `$12` are copied into internal latches once per line, when internal H reaches `0x148` (H40) or `0x108` (H32), two pixels before the V-counter increment. A write takes effect for the fetches of the next line. It is not sampled per cell. Mode 4 has no window; the `$12` latch is gated by the Mode 5 bit there.

Confidence: `hw-measured` (die analysis). The test and the latch point are read from Nuked-MD's gate equations. The test cases above were also simulated, with the pixel output decoded, in H40 and H32. A mid-line write was not simulated. `consensus` with BlastEm (`window_h_latch`/`window_v_latch` loaded at the line change; OR of the two ranges), ares (`Window::begin` latch per line; OR) and Genesis Plus GX (`window_clip`: full line when the vertical test passes, WHP beyond the width fills the line).

#### `$13`, `$14` — DMA length

`$13` is bits 7–0, `$14` is bits 15–8, of an unsigned 16-bit count. Zero means 65 536, not zero. The count is in words for 68k→VDP DMA and for fill, and in bytes for copy. See [DMA](#dma). The official manual describes all three as words; the byte-sized copy count is emulator `consensus` (BlastEm, ares) checked against the FIFO test suite, not a sentence in the manual.

#### `$15`, `$16`, `$17` — DMA source and type

`$15` is source bits SA8–SA1, `$16` is SA16–SA9, `$17` bits 5–0 are SA22–SA17. SA0 is always 0 (word aligned). `$17` bit 6 is SA23 when bits 7–6 are not a fill or a copy, and is the low type bit otherwise.

| `$17` bits 7–6 | operation |
|---|---|
| 00 | 68k→VDP DMA, SA23 = 0 |
| 01 | 68k→VDP DMA, SA23 = 1 |
| 10 | Fill |
| 11 | Copy |

Writing `$17` with bit 7 clear sets a flag that Kabuto found is cleared only by a DMA actually running. A later VRAM address command while the flag is set crashed the console he measured. `hw-measured`, one author, one board generation. Model it as a real hazard, not as a no-op. The flag's exact reset conditions beyond "a DMA clears it" are a [new unknown](#new-unknowns-to-file).

#### `$18`–`$1F`

No Mode 5 register. Writes are ignored. `$1C` on the control port is not the debug register; the debug register is a store to address `$C0001C`.

### Command port

The control port feeds a 17-bit address and a code, in two words, plus a 1-bit latch that says which half is expected.

**Latch clear, word bits 15–14 = `10`:** register write, as above. Latch stays clear.

**Latch clear, word bits 15–14 ≠ `10`:** first half of a command.

```
bit 15 14 | 13 12 11 10 9 8 7 6 5 4 3 2 1 0
   CD1 CD0 | A13 …………………………… A0
```

CD1, CD0 are stored. Address bits A13–A0 are stored. The latch is set. Address bits A16–A14 and code bits CD5–CD2 are not changed by this write.

**Latch set:** this word is the second half, even if bits 15–14 look like a register write.

```
bit 15–8 ignored in practice (write 0)
bit 7     CD5   DMA arm
bit 6     CD4
bit 5–4   CD3 CD2
bit 3     write 0
bit 2–0   A16 A15 A14
```

The latch is cleared. The address register now holds A16–A0. The code is CD3–CD0, with one extra constraint on reads: a read is decoded from the low five bits, so CD4 must be 0. A write is decoded from the low four bits, so CD4 does not select the write target.

CD1 CD0 = `10` on the first word is the register-write prefix above, and that word never becomes the first half of a command. A command code whose CD1 CD0 are `10` (including `0010`) cannot be issued. `0010` is not CRAM read.

| CD4 CD3 CD2 CD1 CD0 | target | longword, address 0, DMA clear |
|---|---|---|
| 0 0000 | VRAM read. The prefetch returns the whole word. | `$00000000` |
| 0 0001 | VRAM write. | `$40000000` |
| 0 0011 | CRAM write. | `$C0000000` |
| 0 0100 | VSRAM read. | `$00000010` |
| 0 0101 | VSRAM write. | `$40000010` |
| 0 1000 | CRAM read. Nine stored bits, returned in the Genesis CRAM bus layout; the unused bits come from FIFO residue. | `$00000020` |
| 0 1100 | Undocumented 8-bit VRAM read. One byte, from the byte at address XOR 1. The other eight bits of the word come from FIFO residue. | bit pattern only: second-word bits 5 and 4 set (`$00000030`). Not a longword Plutiedev lists. |
| 1 0000, 1 0100, 1 1000, 1 1100 | Not a write. CD4 set on a read code is an invalid read. | — |
| other write (low four bits not 0001, 0011 or 0101) | No store. Do not invent a destination. CD4 still does not redirect it. | — |

The longwords are Plutiedev's command page (`https://plutiedev.com/vdp-commands`, fetched 2026-11-29) and they match this bit layout: read CRAM is `$00000020`, which is CD3 = 1 and CD1 CD0 = `00`, code `1000` (0x08), not `0010`. Genesis Plus GX decodes a data-port read with `code & 0x1F` and has cases for 0x00 (VRAM), 0x04 (VSRAM), 0x08 (CRAM) and 0x0C (the 8-bit VRAM read). Its writes use `code & 0x0F`, so bit 4 (CD4) is ignored for the destination. ares sets an internal "command ready" flag from CD4 OR CD0; that flag is not a destination select. What else CD4 does, beyond "a read with CD4 set is invalid, and a write ignores CD4", is `unknown` (Nemesis's FIFO ROM).

**Invalid read.** A data-port read whose code is not one of the four read rows does not complete. Exodus's author reports hardware tests: the CPU waits on that read, and a reset does not recover it; only a power cycle does. BlastEm freezes the CPU into the debugger on the same codes. Genesis Plus GX's comment says the same ("normally locks VDP, hard reset required") but the code only logs and returns. ares logs and completes the read. Implement the lock-up. Confidence: `hw-measured` as reported by the Exodus author, not re-run for this spec; `consensus` of Exodus, BlastEm and the Genesis Plus GX comment. ares is the outlier, not the rule.

**Invalid write.** No RAM is updated. Genesis Plus GX still charges a FIFO entry two slots when CD2 and CD1 are both 0, and one slot otherwise, even though the entry stores nothing. That slot cost is `single-source`. Do not treat an invalid write as a free no-op, and do not treat it as a VRAM write.

CD5 can arm a new DMA when register `$01` bit 4 is set. A 68k→VDP transfer or a copy starts from this second write. A newly armed fill starts after a data-port write drains from the FIFO. See [Fill](#fill) for the M1 and CD5 rules during a running fill.

**What clears the latch (the "pending flag" of the two-word command):**

| event | latch |
|---|---|
| Second control word | cleared, command accepted |
| Data-port read | cleared |
| Data-port write | cleared |
| Status read (control-port read) | cleared |

Status read clears the latch in ares, BlastEm, Genesis Plus GX and Exodus. `consensus`. BlastEm's control-port read clears the two-word command latch together with the sprite overflow and collision flags.

The address does not increment on a control write. It increments when a data-port read or write is accepted, and when a DMA beat completes.

Setting up a read causes the VDP to fetch the addressed word into the read buffer at the next opportunity (a free slot, and a VRAM read takes two byte fetches in 64 KiB mode). The CPU's read of the data port returns the buffer and then arms the fetch of the next word at address+increment. If the buffer is empty, the CPU is stalled until the fetch completes.

Kabuto measured a collision: if the 68000 writes the control port in the window after a VRAM data read but before the VDP has finished the *next* prefetch and the increment, a register-shaped write is combined (AND) with the address, either before or after the increment, and that mangled value is what gets written as the register number and data. The register write still happens, because the top two bits already selected it. `hw-measured`. The exact cycle window is a [new unknown](#new-unknowns-to-file); the FIFO test ROM is the oracle.

CRAM and VSRAM are word devices. Their address is the byte address shifted right by 1, and only the low bits are decoded (CRAM: 6 bits, 64 entries; VSRAM: enough bits for the populated words, nominally 40). A CRAM or VSRAM read returns the stored word in the low bits and fills the unused high bits from bus residue (BlastEm keeps the previous FIFO word's unused bits). `single-source` for the residue source; the fact that unused bits are not driven by the RAM is `consensus`.

### FIFO

Four entries. Each entry holds:

- the 16-bit data word
- the address to write (the address register's value at the moment the word was pushed)
- the code (target)
- a delay before the entry may be popped
- for 64 KiB VRAM, a phase: low byte still to do, or high byte still to do

A data-port write, and a 68k→VDP DMA beat, push one entry and **then** add the auto-increment to the address register. The increment is not delayed until the VRAM write. A full FIFO stalls the writer (68000 DTACK held, or the DMA beat withheld) until a pop frees an entry.

Pop rules, 64 KiB VRAM write (code 0001):

1. One slot writes the byte at address XOR 1, which is the high byte of the word on the 68000 bus (the VDP's internal byte lane is swapped relative to the 68000; Kabuto).
2. A later slot writes the other byte at the original address.
3. The entry is freed only after the second byte.

So one VRAM word costs two slots. CRAM, VSRAM, and VRAM while the 128 KiB map is selected, cost one slot per word: the whole word is written in that slot. Kabuto measured the resulting throughput; see [DMA](#dma).

The entry is not eligible on the slot in which it was pushed. BlastEm waits 3 slots (`FIFO_LATENCY` 3). ares loads a latency of 2 and can pop on the second later slot. Both are tuned to Nemesis's FIFO test ROM. **Divergence.** The test ROM is the authority; until it is run, implement the BlastEm delay of 3 slots and tag the test `single-source`.

Refresh slots do not pop the FIFO. A refresh slot also blocks a 68k→VDP DMA *source* read on the immediately following slot. ares does this on every line: the refresh tick sets a flag that is still set when the next tick decides whether to fetch. BlastEm's inactive-line path passes the real slot into that test, so the slot after a refresh is skipped there too. BlastEm's active-line path passes a sentinel of −1, and the test treats −1 as "not after a refresh", so the active line does not apply the block. Kabuto measured the fast path skipping two internal cycles, five times a line, at each refresh. The block stands (`consensus` of ares, BlastEm's inactive path, and Kabuto). The −1 sentinel is a BlastEm active-path quirk, not a second rule. The source read itself is not limited to `~` slots; see [DMA](#dma).

Empty and full, as seen in the status register, track this queue. Empty means no entry is waiting. Full means a push would stall. The flags update when the push or the pop happens, not at the end of the line.

VRAM byte order is why a fill and a copy look byte-swapped. In the 64 KiB map the DRAM stores bytes in the opposite order from the 68000, and the VDP swaps them back on the port. Internal copies and fills that write a single byte go through the swapped lane, so the byte lands at address XOR 1. Kabuto, `hw-measured`.

### Slot schedule

A line is a fixed sequence of memory slots. The sequence below is Kabuto's, for an active line with the display enabled and the horizontal mode stable for the whole line. It is not the schedule of every line. Deep vertical blank, the borders, and any line with the display disabled use the inactive pattern in the third column. The line at internal V `0x1FF` (the line before the first active line) keeps the active pattern when the display is enabled, because line 0's sprites are fetched there. The first line of vertical blank is a partial exception, described after the tables.

Symbols:

| symbol | meaning |
|---|---|
| `H` | Horizontal scroll. One 32-bit read: plane A word, then plane B word. |
| `s` | Sprite pattern, phase 3. One 8-pixel tile row. |
| `S` | Sprite attributes, phase 2. Tile word and X word. |
| `A` | Plane A or window nametable word. |
| `B` | Plane B nametable word. |
| `a` | Plane A or window pattern, one 8-pixel row. |
| `b` | Plane B pattern, one 8-pixel row. |
| `~` | External slot. The FIFO may pop here. A DMA source read is not special to this symbol; see [DMA](#dma). |
| `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |

Each access is 32 bits wide. That is one tile row, or two nametable words, or a sprite's tile word plus its X word, or both planes' scroll words. `A` then later `a` are separate slots; the 32-bit width is why a nametable fetch can carry a second word that Mode 4 and the debug-border logic observe, but Mode 5 nametable rendering uses the addressed word.

The pattern, in Kabuto's notation:

```
H40: H ssss A s aa B s bb  ((A ~ aa B S bb) × 3   A r aa B S bb) × 5   ~ ~   s × 23   ~   s × 11
H32: H ssss A s aa B s bb  ((A ~ aa B S bb) × 3   A r aa B S bb) × 4   ~ ~   s × 13   ~   s × 13   ~
```

The H32 string is Kabuto's. The die model and BlastEm put the external slot inside the H32 sprite burst one slot later: `~ ~ s × 14 ~ s × 12 ~`. The H32 table below follows the die model and BlastEm (E14 at slot 157) since the implementation round of 2026-11-30 (reference 169). Kabuto's slot 156 is noted on that row. See [H32 X column](#h32-x-column-die-model) and [U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md).

Active-line counts: H40 is 210 slots, 18 external, 5 refresh, 40 sprite-pattern, 20 sprite-mapping. H32 is 171 slots, 16 external, 4 refresh, 32 sprite-pattern, 16 sprite-mapping. The sprite-pattern counts are the per-line pixel budgets (40×8 = 320, 32×8 = 256). Inactive-line counts are in the paragraphs after each table. They are not these numbers.

Slot 0 of the tables is the `H` fetch. It is not pixel 0. Walk two pixels per slot. Kabuto's anchor for H40: of the 15 external slots inside the repeated tile pattern, the first falls in horizontal blank, and the next falls at display X = −3. The derived X column uses that anchor and 2 pixels per slot. It is arithmetic on a measured pattern, not a second measurement. CRAM dots land on these external slots; the visible ones are called out.

| E | slot | display X (derived) | visibility |
|---:|---:|---:|---|
| 0 | 14 | -19 | In horizontal blank. Invisible for CRAM dots. |
| 1 | 22 | -3 | Anchor: display X = −3. Kabuto, oscilloscope/capture. |
| 2 | 30 | 13 | Active. Visible. |
| 3 | 46 | 45 | Active. Gap is 32 px because a refresh block was skipped. |
| 4 | 54 | 61 | Active. Visible. |
| 5 | 62 | 77 | Active. Visible. |
| 6 | 78 | 109 | Active. Refresh block skipped. |
| 7 | 86 | 125 | Active. Visible. |
| 8 | 94 | 141 | Active. Visible. |
| 9 | 110 | 173 | Active. Refresh block skipped. |
| 10 | 118 | 189 | Active. Visible. |
| 11 | 126 | 205 | Active. Visible. |
| 12 | 142 | 237 | Active. Refresh block skipped. |
| 13 | 150 | 253 | Active. Visible. |
| 14 | 158 | 269 | Active. Visible. Last of the 13 well-visible mid-tile slots. |
| 15 | 173 | 299 | Active. First of the two adjacent end-of-tiles slots. |
| 16 | 174 | 301 | Active. Second of those two. Well visible. |
| 17 | 198 | 349 | Horizontal blank, after the sprite-pattern burst. Invisible. |

The die model reproduces this H40 column exactly. A CPU loop streaming CRAM writes into entry 0 during active display changes the backdrop at display X = −3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 237, 253, 269, 299 and 301, and at no other X (Nuked-MD sim, decoded DAC output). E0 and E17 fall in blanking. In internal-H terms: slot `k` of the table starts at internal H `0x1E9 + 2k` (mod `0x200`; the VRAM RAS of the `H` fetch falls at `0x1E9`), and the CRAM write it makes reaches the DAC two pixels later. E1 starts at `0x015`, so its dot leaves the DAC at `0x017`, which is X = `0x017` − `0x01A` = −3. Hence dot X = (internal H of the slot) − `0x018`. The `0x018` in that formula is the slot start plus the two-pixel write-to-DAC delay, measured from an active start at `0x01A`. It is not the active start, and a model that starts the picture at `0x018` and draws the dot at the slot's own count gets the same dot X but puts the whole picture, both borders and every pixel-timed raster effect two pixels early against HSYNC, the H blank flag and the HV counter (re-checked 2026-11-30, VDP-H40, below).

#### H32 X column (die model)

H32 follows the same rule: two pixels per slot, slot 22 at display X = −3, dot X = internal H of the slot − `0x018`. As in H40, the die model shows the dot at the DAC two pixels after the slot starts, with X = 0 at internal H `0x01A`; the H32 picture position this needs is the die model's, not Exodus's (see [Horizontal sections](#horizontal-sections)). Measured the same way on the die model, H32 dots land at X = −3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 235, 237 and 267. The last one is in the right border, which shows the backdrop up to X = 269, so it is visible.

| E | slot | internal H | display X | visibility |
|---:|---:|---:|---:|---|
| 0 | 14 | `0x005` | −19 | In blanking. Invisible. |
| 1 | 22 | `0x015` | −3 | Left border. Visible. |
| 2 | 30 | `0x025` | 13 | Active. |
| 3 | 46 | `0x045` | 45 | Active, after a refresh block. |
| 4 | 54 | `0x055` | 61 | Active. |
| 5 | 62 | `0x065` | 77 | Active. |
| 6 | 78 | `0x085` | 109 | Active, after a refresh block. |
| 7 | 86 | `0x095` | 125 | Active. |
| 8 | 94 | `0x0A5` | 141 | Active. |
| 9 | 110 | `0x0C5` | 173 | Active, after a refresh block. |
| 10 | 118 | `0x0D5` | 189 | Active. |
| 11 | 126 | `0x0E5` | 205 | Active. |
| 12 | 141 | `0x103` | 235 | Active. First of the two end-of-tiles slots. |
| 13 | 142 | `0x105` | 237 | Active. |
| 14 | 157 (die, BlastEm, current table) / 156 (Kabuto) | `0x123` / `0x121` | 267 / 265 | Right border. Visible either way. |
| 15 | 170 | `0x1E7` | — | Blanking. Invisible. |

Confidence: `hw-measured` by die analysis (Nuked-MD sim, VRAM-bus trace for the slot positions and DAC output for X). BlastEm's H32 line has its mid-burst external slot at its `hslot` 145, which is internal H `0x122`–`0x123`, so BlastEm agrees with the die on E14 (`consensus` of the die model and BlastEm against Kabuto's string). E0 to E13 and E15 also follow from Kabuto's string plus the H40 anchor rule, so only E14 depends on which string is right. A console capture of H32 CRAM dots settles it ([U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md)).

**Which lines use which column.** Four rows:

1. Active picture rows with the display on. Second column. External slots are only the `~` cells. Refresh slots are the five (H40) or four (H32) `r` cells. FIFO pops only on `~`.
2. Internal V = `0x1FF` with the display on. Same active column, from internal H `0x14F` (H40) or `0x10F` (H32) onward; see *Where the schedule switches* below. Exodus treats this line as active for access limits and reads sprite mapping on it, which is what line 0's sprites need. ares clears its vblank flag on this line at the vertical-increment point, not at the start of the line, so the fetches before that point still see vblank.
3. Deep blank, the borders (other than that `0x1FF` line), and any row with the display disabled. Third column. Every former rendering slot is external, except slot 6, which is a refresh. H40: 6 refresh, 204 external. H32: 5 refresh, 166 external. DMA source reads are the external slots minus the slot after each refresh: 198 (H40) and 161 (H32). Software does not have to turn the display off to get this bandwidth during deep vertical blank. The previous text, which kept the active `~` count through vertical blank, understated that bandwidth by about eleven times.
4. The first line of vertical blank. It is the inactive column except for two sprite-pattern fetches at its start; see *Where the schedule switches*. Kabuto measured only four pattern fetches on the line after the last active line, before the prefetch for line 511 resets the sprite index. These are those four: two before the V-counter increment and two after it.

**Where the schedule switches.** The choice between the active and the inactive column is made per line, but it does not change at slot 0. It changes at internal H `0x14F` (H40) or `0x10F` (H32), the third slot after the V-counter increment (`0x149`→`0x14A`, `0x109`→`0x10A`). In the slot numbering of the tables (slot 0 is the `H` fetch, internal H `0x1E9` in both modes), that is slot 179 (H40) or slot 147 (H32). The slot-schedule change therefore lands inside the sprite-pattern burst:

| transition | H40 | H32 |
|---|---|---|
| Last active line → first blank line (V `0x0DF`→`0x0E0` in V28, `0x0EF`→`0x0F0` in V30) | Slots 0–178 of the last active line's row are the active column. Slots 175 and 176 fetch sprite patterns before the V increment, and 177 and 178 fetch them after it. From slot 179 the inactive column applies, and it stays for every slot until the next switch. | Same, with slots 143–146 as the four fetches and the inactive column from slot 147. |
| Line `0x1FE` → line `0x1FF` (display on) | Slots 0–178 of the `0x1FE` row are the inactive column. Slots 175–178 are external, because the line is still inactive. The active column applies from slot 179: 19 sprite-pattern fetches, E17 at 198, 11 sprite-pattern fetches, then the whole `0x1FF` row. | Inactive through slot 146; active from slot 147 (the rest of the burst with its mid-burst external E14, and the end external at 170). |

The burst that starts on line `0x1FF` is phase 3 for line 511. There was no phase 2 on line `0x1FE`, so it fetches with whatever phase 2 last left in its buffer (the die model refetched the tile rows phase 2 had prepared for the first blank line). Its pixels are never shown. Line 0's own phase 2 runs on the `0x1FF` row and its phase 3 starts at slot 175 of that row.

DMA and FIFO budget, H40: on the last active row, the active `~` slots E0–E16, then every slot from 179 to 209 (the inactive column has no refresh there); on the `0x1FE` row, every inactive external slot up to slot 178 (slots 175–178 included), then E17 at 198. H32 is the same with 147 for 179, 143–146 for 175–178, and E14/E15 for E17. Every inactive refresh slot (6, 38, … 166) is before the switch, so the last active row keeps the active line's five (H40) or four (H32) refreshes, and the `0x1FE` row has all six or five.

Confidence: `hw-measured` by die analysis. Our simulation of Nuked-MD, NTSC V28, display enabled, H40 and H32, traced RAS/CAS/OE/WE on the VRAM bus with the internal H and V counters, and classified every access by address. The four fetches agree with Kabuto's `hw-measured` count. Other line counts (V30, PAL) use the same V-counter comparison and are expected to switch the same way. Only NTSC V28 was simulated.

The third column is the inactive pattern, not "display disabled" alone. Exodus selects it when the display is off or the row is outside the active scan, and its comment records one extra refresh on non-active lines. ares replaces exactly one sprite-pattern fetch (the fetch it numbers 38 in H40 and 30 in H32, which is slot 6 of these tables) with a refresh when its display-enable latch is clear, and that latch is clear for the whole of vblank as well as when the register bit is off. BlastEm's inactive line runs an external operation on every slot that is not a refresh, and its H40 refresh list has six indices (26, 59, 90, 122, 154, 250 in its own numbering). The sixth is this inactive slot, not a sixth refresh on the active line. Its H32 inactive list is commented as a guess. Genesis Plus GX's blank DMA rate is 204 external slots (H40) or 166 (H32), then one source slot removed per refresh, and the refresh counts it subtracts are 6 and 5, giving 198 and 161 source words on a fast destination. The blank test is "status bit 3 set, or register `$01` bit 6 clear", so vertical blank and display-off share that rate.

**The sixth refresh, die-model result (2026-11-30).** In the simulated die model, a deep-blank line and a display-disabled active line both have six refreshes in H40 (internal H `0x1F5`, which is slot 6, then `0x035`, `0x075`, `0x0B5`, `0x0F5`, `0x135`) and 204 external slots, and five refreshes and 166 external slots in H32. That makes the sixth refresh `hw-measured` by die analysis. What the die-model trace does not show is the 68000-side DMA source block after each refresh, so 198 versus Kabuto's 200 source words is still open ([U-0114](../../unknowns/U-0114-md-vdp-inactive-line-sixth-refresh.md)). The paragraph that follows is the earlier reasoning, kept for the DMA count.

**Earlier note: the sixth refresh was not `hw-measured`.** Kabuto's fast-DMA measurement is that the VDP skips two internal cycles, five times per line, and that a fast transfer therefore loses 10 slots a line. The 2.4-clocks-per-word fit only closes when almost every slot is free, so this is a measurement of the fast path (blank or display-off), not of the active line. His other sentence, that a disabled display "still does those refresh cycles and uses all other cycles as access slots", names the active-line refreshes and does not mention a sixth. Both can be read as "five refreshes, and the slot after each is blocked". The four cores add a sixth refresh at slot 6. Default for an implementer: the four-core inactive map (slot 6 = `r`), tagged `consensus` of implementations, not `hw-measured`. Kabuto's 10 lost slots is the measurement that would overturn it. The difference is two source slots a line, about one percent, which is much smaller than the vertical-blank bandwidth error above. The test ROM counts lost slots on a display-off line and on a deep-blank line separately. H40: 12 lost (198 source words) versus 10 lost (200 source words). They might differ from each other.

Switching H32/H40, or disabling the display, in the middle of a line does not blend the two patterns in any documented way. Kabuto's observed effects of toggling register `$0C` bit 7 mid-line include a line counter that skips, a line counter that double-steps, sprites dropping out, and garbage cells. There is no complete pattern for those partial lines. `U-0002`. Display enable is sampled per slot for the fetch pattern. How soon status bit 3 follows a mid-line change of the same bit is a different question; see [Status register](#status-register).

### H40 active line, normal clock select (register $0C bits 7 and 0 both 1)

| slot | symbol | inactive line | what the slot does |
|---:|:---:|:---:|---|
| 0 | `H` | `~` | Horizontal scroll. One 32-bit read: plane A scroll word then plane B scroll word. |
| 1 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 2 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 3 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 4 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 5 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 6 | `s` | `r` | Active: sprite pattern, phase 3, one 8-pixel row of one sprite tile. Inactive: VRAM refresh. The following slot is not a DMA source read. |
| 7 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 8 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 9 | `B` | `~` | Plane B nametable. |
| 10 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 11 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 12 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 13 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 14 | `~` | `~` | External slot E0. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 15 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 16 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 17 | `B` | `~` | Plane B nametable. |
| 18 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 19 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 20 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 21 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 22 | `~` | `~` | External slot E1. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 23 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 24 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 25 | `B` | `~` | Plane B nametable. |
| 26 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 27 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 28 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 29 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 30 | `~` | `~` | External slot E2. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 31 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 32 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 33 | `B` | `~` | Plane B nametable. |
| 34 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 35 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 36 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 37 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 38 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 39 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 40 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 41 | `B` | `~` | Plane B nametable. |
| 42 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 43 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 44 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 45 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 46 | `~` | `~` | External slot E3. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 47 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 48 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 49 | `B` | `~` | Plane B nametable. |
| 50 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 51 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 52 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 53 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 54 | `~` | `~` | External slot E4. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 55 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 56 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 57 | `B` | `~` | Plane B nametable. |
| 58 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 59 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 60 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 61 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 62 | `~` | `~` | External slot E5. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 63 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 64 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 65 | `B` | `~` | Plane B nametable. |
| 66 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 67 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 68 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 69 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 70 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 71 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 72 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 73 | `B` | `~` | Plane B nametable. |
| 74 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 75 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 76 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 77 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 78 | `~` | `~` | External slot E6. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 79 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 80 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 81 | `B` | `~` | Plane B nametable. |
| 82 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 83 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 84 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 85 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 86 | `~` | `~` | External slot E7. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 87 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 88 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 89 | `B` | `~` | Plane B nametable. |
| 90 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 91 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 92 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 93 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 94 | `~` | `~` | External slot E8. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 95 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 96 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 97 | `B` | `~` | Plane B nametable. |
| 98 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 99 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 100 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 101 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 102 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 103 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 104 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 105 | `B` | `~` | Plane B nametable. |
| 106 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 107 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 108 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 109 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 110 | `~` | `~` | External slot E9. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 111 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 112 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 113 | `B` | `~` | Plane B nametable. |
| 114 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 115 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 116 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 117 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 118 | `~` | `~` | External slot E10. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 119 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 120 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 121 | `B` | `~` | Plane B nametable. |
| 122 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 123 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 124 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 125 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 126 | `~` | `~` | External slot E11. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 127 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 128 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 129 | `B` | `~` | Plane B nametable. |
| 130 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 131 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 132 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 133 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 134 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 135 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 136 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 137 | `B` | `~` | Plane B nametable. |
| 138 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 139 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 140 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 141 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 142 | `~` | `~` | External slot E12. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 143 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 144 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 145 | `B` | `~` | Plane B nametable. |
| 146 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 147 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 148 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 149 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 150 | `~` | `~` | External slot E13. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 151 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 152 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 153 | `B` | `~` | Plane B nametable. |
| 154 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 155 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 156 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 157 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 158 | `~` | `~` | External slot E14. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 159 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 160 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 161 | `B` | `~` | Plane B nametable. |
| 162 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 163 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 164 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 165 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 166 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 167 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 168 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 169 | `B` | `~` | Plane B nametable. |
| 170 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 171 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 172 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 173 | `~` | `~` | External slot E15. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 174 | `~` | `~` | External slot E16. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 175 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 176 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 177 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 178 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 179 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 180 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 181 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 182 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 183 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 184 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 185 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 186 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 187 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 188 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 189 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 190 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 191 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 192 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 193 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 194 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 195 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 196 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 197 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 198 | `~` | `~` | External slot E17. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 199 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 200 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 201 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 202 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 203 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 204 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 205 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 206 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 207 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 208 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 209 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |

Active line: external slots 18, refresh slots 5, sprite pattern slots (`s`) 40, sprite mapping slots (`S`) 20. Inactive line: external slots 204, refresh slots 6 (the five active refreshes plus slot 6), DMA source slots 198. The inactive source count is `consensus` of the four cores, not `hw-measured`; Kabuto's fast path loses 10 slots rather than 12. See the slot-schedule section.


### H32 active line, normal clock select (register $0C bits 7 and 0 both 0)

| slot | symbol | inactive line | what the slot does |
|---:|:---:|:---:|---|
| 0 | `H` | `~` | Horizontal scroll. One 32-bit read: plane A scroll word then plane B scroll word. |
| 1 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 2 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 3 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 4 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 5 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 6 | `s` | `r` | Active: sprite pattern, phase 3, one 8-pixel row of one sprite tile. Inactive: VRAM refresh. The following slot is not a DMA source read. |
| 7 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 8 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 9 | `B` | `~` | Plane B nametable. |
| 10 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 11 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 12 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 13 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 14 | `~` | `~` | External slot E0. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 15 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 16 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 17 | `B` | `~` | Plane B nametable. |
| 18 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 19 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 20 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 21 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 22 | `~` | `~` | External slot E1. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 23 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 24 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 25 | `B` | `~` | Plane B nametable. |
| 26 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 27 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 28 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 29 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 30 | `~` | `~` | External slot E2. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 31 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 32 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 33 | `B` | `~` | Plane B nametable. |
| 34 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 35 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 36 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 37 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 38 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 39 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 40 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 41 | `B` | `~` | Plane B nametable. |
| 42 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 43 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 44 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 45 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 46 | `~` | `~` | External slot E3. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 47 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 48 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 49 | `B` | `~` | Plane B nametable. |
| 50 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 51 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 52 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 53 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 54 | `~` | `~` | External slot E4. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 55 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 56 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 57 | `B` | `~` | Plane B nametable. |
| 58 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 59 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 60 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 61 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 62 | `~` | `~` | External slot E5. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 63 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 64 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 65 | `B` | `~` | Plane B nametable. |
| 66 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 67 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 68 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 69 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 70 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 71 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 72 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 73 | `B` | `~` | Plane B nametable. |
| 74 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 75 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 76 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 77 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 78 | `~` | `~` | External slot E6. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 79 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 80 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 81 | `B` | `~` | Plane B nametable. |
| 82 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 83 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 84 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 85 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 86 | `~` | `~` | External slot E7. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 87 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 88 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 89 | `B` | `~` | Plane B nametable. |
| 90 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 91 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 92 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 93 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 94 | `~` | `~` | External slot E8. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 95 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 96 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 97 | `B` | `~` | Plane B nametable. |
| 98 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 99 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 100 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 101 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 102 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 103 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 104 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 105 | `B` | `~` | Plane B nametable. |
| 106 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 107 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 108 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 109 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 110 | `~` | `~` | External slot E9. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 111 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 112 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 113 | `B` | `~` | Plane B nametable. |
| 114 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 115 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 116 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 117 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 118 | `~` | `~` | External slot E10. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 119 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 120 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 121 | `B` | `~` | Plane B nametable. |
| 122 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 123 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 124 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 125 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 126 | `~` | `~` | External slot E11. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 127 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 128 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 129 | `B` | `~` | Plane B nametable. |
| 130 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 131 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 132 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 133 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
| 134 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
| 135 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 136 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
| 137 | `B` | `~` | Plane B nametable. |
| 138 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
| 139 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 140 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
| 141 | `~` | `~` | External slot E12. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 142 | `~` | `~` | External slot E13. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
| 143 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 144 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 145 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 146 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 147 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 148 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 149 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 150 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 151 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 152 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 153 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 154 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 155 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 156 | `s` | `~` | Sprite pattern, phase 3. Kabuto places E14 here. |
| 157 | `~` | `~` | External slot E14, internal H `0x123`, X = 267 (die model and BlastEm; [U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md)). |
| 158 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 159 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 160 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 161 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 162 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 163 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 164 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 165 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 166 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 167 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 168 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 169 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
| 170 | `~` | `~` | External slot E15. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |

Active line: external slots 16, refresh slots 4, sprite pattern slots (`s`) 32, sprite mapping slots (`S`) 16. Inactive line: external slots 166, refresh slots 5 (the four active refreshes plus slot 6), DMA source slots 161. Same confidence note as the H40 inactive count. BlastEm's H32 refresh list is commented as a guess; the 161 still matches Genesis Plus GX's blank rate.


### FIFO stalls and the CPU

A 68000 data-port write while the FIFO is full inserts wait states until a pop frees an entry. The wait is an integer number of slots, hence 16 master clocks per waited slot in normal H40 and 20 in normal H32, with the stretched-sync slots costing whatever that slot's master-clock length is (Exodus's per-section budget, not a flat 16). A data-port read while the prefetch buffer is not ready stalls the same way. Control-port and HV and status reads are not FIFO operations and do not take a VRAM slot. PSG writes do not take a VRAM slot.

The stall is on the 68000 bus. What a Z80 banked read of 68000 space does while a DMA is holding that bus is `U-0006`. The 68000 work-RAM refresh the arbiter steals, and how it lines up with these slots, is `U-0005`. This spec's `r` slots are the VDP's own VRAM refresh, which is a different mechanism.

### DMA

Three operations, selected by register `$17` bits 7–6. All three use the length in `$13`/`$14` and the address/code set by the command. Length 0 means 65 536 beats.

#### 68k → VDP

Armed by CD5 on the second command word, when DMA is enabled and the type is 00 or 01. The VDP requests the 68000 bus immediately (bus request), and the 68000 grants it at the end of its current bus cycle. The 68000 is held off the bus until the length count reaches 0. It is not held for the FIFO to finish draining: the last words can still be in the FIFO after the bus is released. Kabuto (the transfer "ends" while the FIFO still has data, which is why his slow-transfer formula has a negative constant term). `hw-measured`.

While the bus is held, the VDP reads one source word into a holding latch on each slot that is not a refresh and not the slot after a refresh, provided the FIFO has room for it (after the startup delay below). That read is a 68000-bus read. It is not a VRAM slot, and it is not limited to the `~` cells. The FIFO pop that writes the destination is a separate step and stays on external slots, subject to the pop latency above. ares fetches on the non-refresh tick and pushes the latched word into the FIFO when the FIFO is not full. Phase matters for a direct-colour DMA: the source word is prefetched, and the CRAM write happens when the FIFO pops, 2 or 3 slots later depending on the latency divergence. Averages already match either way. The slot-after-refresh block is the rule in the FIFO section; BlastEm's active-line sentinel that skips the block is the quirk noted there, not a reason to drop the block.

Source byte address = (SA23–SA1 as defined above) × 2. Only SA16–SA1 increment; they wrap inside 16 bits. SA23–SA17 stay put. The read is a normal 68000-space word read (ROM, RAM, or anything else decoded there). Kabuto measured the same rate for ROM and for RAM on the boards he tried; he was not sure he had tried the fast clock-select modes.

The FIFO then writes the word with the ordinary pop rules. Destination behaviour:

| destination | slots per word | notes |
|---|---|---|
| VRAM, 64 KiB map | 2 | Two byte writes. The FIFO fills, and the source read stalls on a full FIFO. |
| VRAM, 128 KiB map | 1 | Word write. Bit 0 of the address is ignored. |
| CRAM | 1 | One palette entry per beat. A beat during active display is a CRAM dot. |
| VSRAM | 1 | One scroll word per beat. Addresses past the populated VSRAM do not wrap into VRAM. |

Startup: the bus is taken at once, but the first source read waits a few slots. BlastEm waits 3 slot-times and comments that a logic-analyser capture of a direct-colour demo looked like 4, while 4 failed Nemesis's FIFO wait-state test. ares loads a preload of 7 on the second command word, commented as tuned to the same demos. **Divergence.** The FIFO test ROM plus a direct-colour DMA capture decide. Until then, 3 slots is the value that has been checked against the wait-state test (`single-source`).

Kabuto's measured cost, on top of the 68000 instructions around the transfer, in 68000 clocks (`hw-measured`):

| kind | extra 68000 clocks |
|---|---|
| Fast (CRAM, VSRAM, 128 KiB VRAM) | `words × 2.4 + 5.6` |
| Slow (64 KiB VRAM) | `max(words × 2.4 + 5.6, words × 4.7 − 6)` |

A normal H40 slot is 16 master clocks = 16/7 ≈ 2.29 68000 clocks, close to the 2.4. The 2.4 is an empirical fit, not a slot count: it folds the startup and the refresh-pair skips into one coefficient. The slow path approaches two slots per word, close to the 4.7, because 64 KiB VRAM is FIFO-bound (the DMA ends while the FIFO still holds data, which is why the slow fit can go negative). The constants are the startup and the early release. Use the slot rules to implement the transfer. Use the formulas as the acceptance check. Do not also add a startup of 5.6 on top of a slot model that already waits out its own startup, and do not add the 2.4 again as a per-word tax.

The "five skips" in the fast formula is Kabuto's count: five refresh pairs, 10 slots lost. The inactive-line default in this spec has six refreshes, so a blank-line check that adopts the sixth refresh should expect six pairs, not five. That is the same 198-versus-200 test as the slot-schedule section. Active-line fast DMA is still five pairs, because slot 6 is a sprite-pattern fetch there, and the destination is usually the limiter only on the slow path. On an inactive line a fast destination (one slot per word) is limited by the source block: 198 words (H40) or 161 (H32) under the six/five-refresh default. A 64 KiB VRAM destination needs two pops per word and those pops use external slots, which refresh does not provide: 204/2 = 102 words (H40) or 166/2 = 83 words (H32). The source opportunities (198, 161) are more than that, so the destination limits. Active-line throughput is unchanged: 18 or 16 external slots, so 9 or 8 words of 64 KiB VRAM, and a fill is one less than the external count because the data-port word consumes the first pop.

#### Fill

The Mode 5 contract for 64 KiB VRAM, CRAM and VSRAM fills follows BlastEm
under the 2026-12-09
[CLEAN-ROOM rule](../../process/CLEAN-ROOM.md). Each rule is
`single-source (BlastEm)` at
`libretro/blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb`.

**Initial write and generated beats.** A type-10 fill armed by CD5 starts
with a normal CPU data-port write. Enqueue the original 16-bit word with the
current byte address and write code, then add register `$0F` to the address.
This entry has ordinary FIFO latency and consumes no DMA length. CRAM and
VSRAM retire it as one full-word write, and 64 KiB VRAM retires it in two byte
slots as described under [FIFO](#fifo). Draining the FIFO with CD5 set and
fill selected sets the running flag. The first generated beat can occur on
the next external write slot. Evidence — `vdp.c` `vdp_data_port_write`
[L6044–L6080](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6044-L6080)
and `external_slot`
[L1176–L1208](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1176-L1208),
[L1209–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1209-L1268).

On an external write slot with a running fill and an empty FIFO, reuse the
write code of the last FIFO push (the ring slot immediately before the
next-push index, modulo four). Apply the following rules from the **first**
generated beat onward.

| Stored write code | Value written at the current byte address |
|---|---|
| 64 KiB VRAM | High byte of the last pushed word, at address XOR 1. |
| CRAM | Full 16-bit residual word in the ring slot at the **next-push index**. The word index is A6–A1. |
| VSRAM | The same full residual word and word index. An index beyond the board's populated words suppresses the store. |

CRAM and VSRAM replace the word in one slot. Both byte lanes come from that
word, and A0 has no effect. The next-push slot can contain a retired word,
or zero if it has never been written since initialization. Generated beats
leave the push index and slot words in place, so consecutive beats use the
same residual word until ordinary FIFO activity changes the index. For example, if the CPU
trigger word occupies slot 2, the trigger writes its own word and generated
CRAM/VSRAM beats use the old word in slot 3. On each beat, use the pre-increment address for the store and add the current
register `$0F` once to the live address. An odd increment affects only
address progression, and an increment of zero repeats the address. Also
increment the low 16 source bits and decrement the 16-bit length once per
beat, even when VSRAM suppresses the store. Length reaching zero clears
the running flag and CD5. Evidence — `vdp.c` `init_vdp_context_int`
[L182–L189](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L182-L189),
`write_cram_internal` / `write_cram`
[L430–L447](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L430-L447),
`vdp_advance_dma` / `external_slot`
[L1157–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1268),
and `vdp.h`
[L17–L22](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.h#L17-L22),
[L164](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.h#L164).

**Control writes during a running fill.** The 68000 can write the control
port while the fill runs. The first command half sets the low address and
code bits and restores the latched high address bits. The second half replaces
the high address bits and completes the live code. In BlastEm, a register
write with the command latch clear also updates the low address and code
bits before applying the register value. Register `$0F` supplies the
increment on each subsequent beat. A generated beat takes its address
from the live command and its target from the last pushed FIFO entry.
Thus a running VRAM fill can write VRAM bytes at the newly commanded
CRAM/VSRAM byte address until a push with the new code drains. Control
writes alone leave the retained FIFO target intact. Evidence — `vdp.c`
`vdp_control_port_write`
[L5954–L5967](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5954-L5967),
[L6004–L6025](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6004-L6025),
and `vdp_advance_dma` / `external_slot`
[L1157–L1208](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1208).

**CPU data-port write during a fill.** With CD5 set and fill selected, the
write clears the running flag before checking for FIFO room. With CD5 clear,
the running flag stays set and the queued entries take priority over fill
beats until the FIFO is empty. In both cases the CPU can enqueue as soon as
there is room. For a full FIFO, BlastEm advances the VDP in 16-master-clock
(H40) or 20-master-clock (H32) steps until a slot frees up. The CPU port handler
accounts for that wait to the next 68000 clock boundary. The CPU need only wait
for enqueue, and the memory write follows at ordinary FIFO latency. The push
captures the live address and code and advances the address by the current
increment. When that FIFO drains with CD5 still set and fill selected, fill
resumes with the remaining length at the live address, using the last push's
target and the corresponding FIFO value rule. Evidence — `vdp.c`
`vdp_data_port_write`
[L6044–L6080](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6044-L6080),
`external_slot`
[L1176–L1188](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1176-L1188),
[L1259–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1259-L1268),
and `genesis.c` `vdp_port_write`
[L1056–L1074](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/genesis.c#L1056-L1074),
[L1115–L1129](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/genesis.c#L1115-L1129).

**Clearing DMA enable.** Clearing register `$01` bit 4 (M1) leaves the
running flag and CD5 intact. A second command word with M1 clear preserves
CD5 while updating the other command bits. With M1 set, the second word
replaces CD5, and clearing CD5 that way leaves an already-running fill
running. The running fill is gated by the running flag, fill type and FIFO
emptiness. The status DMA bit reflects CD5. Consequently, in the sequence
from reference 685, software clears M1, sets the increment to two and selects CRAM.
If the fill still has beats left when the CPU writes the data port, the write
pauses it, enqueues the CRAM word, and increments the address. On FIFO drain
the remaining fill beats target CRAM, starting at the post-push address if
there are no intervening writes. If the old fill finished before the push,
CD5 has already cleared and the CRAM word is an ordinary write. Evidence —
`vdp.c` `vdp_reg_write`
[L5887–L5909](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5887-L5909),
`vdp_control_port_write`
[L5954–L6003](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5954-L6003),
`vdp_advance_dma` / `external_slot`
[L1157–L1185](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1185),
and `vdp_status`
[L6168–L6170](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6168-L6170).
Hardware confirmation of M1 and exact /DTACK timing remains in
[U-0602](../../unknowns/U-0602-md-vdp-fill-disable-and-retarget.md).

**ares comparison.** Upstream ares latches the data from the next FIFO
position when a CRAM/VSRAM entry retires, and uses that latch for generated
beats. It uses the live command target for those beats. BlastEm samples the
next-push slot on each generated CRAM/VSRAM beat and uses the last push's
target. The two FIFO positions can coincide when the retiring entry is the
only one queued. In ares, clearing M1 also leaves a pending fill intact, and
the second command word can set the pending bit but always preserves an
existing set bit. Evidence — `ares-emulator/ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f`
`FIFO::advance`
([fifo.cpp L7–L20](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/fifo.cpp#L7-L20)),
`DMA::run` and `DMA::fill`
([dma.cpp L20–L30](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/dma.cpp#L20-L30),
[L48–L64](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/dma.cpp#L48-L64)),
and `writeControlPort`
([io.cpp L171–L193](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/io.cpp#L171-L193),
[L226–L240](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/io.cpp#L226-L240)).
Console confirmation of the word source remains in
[U-0101](../../unknowns/U-0101-md-vdp-cram-vsram-fill-source.md).

#### Copy

**Which command starts it.** Register `$17` = `11` (bits 7–6) selects copy. The copy starts on the second control word when that word has CD5 = 1 (with register `$01` bit 4 set, as for every DMA) **and CD4 = 1**. CD3–CD0 are not used: the destination is always VRAM. Sega documents exactly one form: first word CD1 CD0 = `00` plus destination A13–A0, second word `1 1 0 0 0 0 A15 A14` in bits 7–0. That is code `110000`, longword `$000000C0` for destination 0. Sega Technical Overview 1.00, "VRAM COPY" register page (p. 45): second `$C00004` word `1 1 0 0 0 0 DA15 DA14`. The Mega Drive/32X Address Checker Spec in the Genesis Technical Bulletins lists the same lower word for copy (`CD5 CD4 CD3 CD2` = `1 1 0 0`, hex `C`). The Genesis Software Manual's copy page has the same layout, but its OCR has lost the bits. Confidence: `official` for code `110000`.

Do not gate the copy on the VRAM-write code. A copy issued with the documented longword has CD1 CD0 = `00` (the read prefix), and a VRAM-write code (`100001`) has CD4 = 0. Code `110001` (CD4 set, write bits set) also copies. Evidence: Nuked-MD sim, three copies of four bytes. Code `110000` made four VRAM writes. Code `100001` made none. Code `110001` made four. Exodus (`exodus-linux@07fe89d:Devices/315-5313/S315-5313_General.cpp:2673–2682`) states that hardware tests showed CD0–CD3 ignored and the target always VRAM. Genesis Plus GX (`vdp_ctrl.c:3166–3171`) copies only when CD4 is set and ignores CD0–CD3. Confidence: `hw-measured` (Exodus's report, and die analysis) for "CD4 must be set; CD3–CD0 ignored". BlastEm (TODO at `vdp.c:1337`), ares (`DMA::copy`) and jgenesis (`progress_vram_copy_dma`) copy whatever the code is; they are the outliers.

**CD4 = 0 with type copy.** Exodus and the Genesis Plus GX comment say the VDP locks up hard and needs a power cycle. In the die model the copy wrote nothing, and the next copy and the next data-port write worked normally. **Divergence**, [U-0300](../../unknowns/U-0300-md-vdp-copy-cd4-clear.md). Implement "no VRAM write". Record the event as a hardware-lint observation (as for the `$17` hazard in prior discussion F3). Do not model a lock-up until a console settles it.

Type 11. Does not use the 68000 bus. Does not use the FIFO. Each length beat is one byte: a slot reads the byte at (source low 16 bits) XOR 1, and a later slot writes it at (destination) XOR 1. Source low 16 bits and destination advance by 1 and by the auto-increment respectively. Length counts bytes. Two slots per byte, so a copy is slower than a fill of the same length.

Copy is a VRAM operation. Because CD3–CD0 are ignored, there is no "copy aimed at CRAM or VSRAM": such a code still copies VRAM to VRAM (Exodus hardware-test comment; die model for the codes tried). CD4 clear is [U-0300](../../unknowns/U-0300-md-vdp-copy-cd4-clear.md). A 68k→VDP or fill DMA whose code is not a write stays [U-0111](../../unknowns/U-0111-md-vdp-dma-read-and-nontarget-copy.md).

#### Other DMA hazards

- A VRAM *read* code with CD5 set can start a DMA. Kabuto: it sometimes crashes and sometimes does not, depending on timing. Do not define a successful read-DMA. `unknown`.
- A 128 KiB ROM page-wrap abort of CRAM DMA, claimed in some older notes, is false. Kabuto tested it. `hw-measured`.
- Filling or copying while the CPU also writes the data port merges into the same FIFO and address. The manual forbids it because the address register is shared, not because the bus is held.
- Switching the 128 KiB bit while the FIFO still holds a word (easy: a register write immediately after a DMA, even in blanking) produced, on Kabuto's board, DMAs that did nothing or writes that landed in VSRAM. `hw-measured`, single setup. Treat as undefined FIFO state; the safe software rule is to wait until empty.

### Horizontal sections

Internal H counts one step per pixel. The ranges are the internal H count at which each kind of pixel leaves the DAC. The H40 ranges are Exodus's, from logic-analyser captures on 2012-11-02 and 2012-11-03 (`hw-measured`), and the die model reproduces every H40 row exactly. The H32 rows are the die model's; Exodus's H32 table differs by two pixels and is kept beside it. Master-clock columns sum to 3420.

**How the die model was read (2026-11-30, VDP-H40).** Nuked-MD sim, NTSC V28, line 100, display on, backdrop one colour, plane A filled with a second colour, and cell columns 0 and 31 (H32) or 39 (H40) given a third tile. The DAC RGB output and the H counter `l106` were sampled on every rising edge of the VDP's `i_clk1` input, which runs at twice the pixel rate, and both samples of every pixel agree. Cell column 0 leaves the DAC at internal H `0x01A`–`0x021` in both modes. The last column ends at `0x159` (H40) and `0x119` (H32). HSYNC (`o_hsync` low), the H blank status bit and the counter jumps land where Exodus puts them in both modes (see [Horizontal counter](#horizontal-counter)), so the H32 difference is in the picture position alone, not in the counter or the sync.

H40, register `$0C` = normal (bits 7 and 0 set). Internal H:

| section | internal H | pixels | master clocks per pixel | master clocks |
|---|---|---:|---|---:|
| Left border | `0x00D`–`0x019` | 13 | 8 | 104 |
| Active | `0x01A`–`0x159` | 320 | 8 | 2560 |
| Right border | `0x15A`–`0x167` | 14 | 8 | 112 |
| Front porch, right blank | `0x168`–`0x16C`, then `0x1C9`–`0x1CC` | 9 | 8 | 72 |
| Horizontal sync | `0x1CD`–`0x1EC` | 32 | mixed, see below | 314 |
| Back porch, left blank | `0x1ED` (1 pixel) then `0x1EE`–`0x00C` | 32 | first pixel 10, then 8 | 258 |
| Total | | 420 | | 3420 |

Confidence for the H40 rows: `hw-measured` twice, by Exodus's logic analyser and by die analysis, which agree to the pixel. Kabuto's 13 left and 14 right border pixels and his stretch "24 pixels after the right edge, 10 after the last rendered pixel" agree as well.

The sync region's 314 master clocks are Exodus's subdivided run (15, 2, 15, 2, 15, 2, 13 EDCLK ticks at the dividers in the Timing.cpp header comment). Implement that budget. ares approximates the same stretch as 17 slots whose EDCLK pattern sums to 332 master clocks while the counter is in external `0xE6`–`0xF6`. Applied naively on top of a 211-step counter that is otherwise 16 master clocks per step, that code sums to 3436, which is not 3420. **Divergence.** The line length to hit is 3420. BlastEm does hit 3420: 210 slots, 17 of them replaced by the stretched costs `19,20,20,20,18,20,20,20,18,20,20,20,18,20,20,20,19` (those 17 sum to 332, and 210×16 − 17×16 + 332 = 3420).

H32. The first three columns are the die model's and are the ones to implement. The last two are Exodus's table, kept because they disagree:

| section | internal H (die model) | pixels | master clocks | Exodus internal H | Exodus pixels |
|---|---|---:|---:|---|---:|
| Left border | `0x00C`–`0x019` | 14 | 140 | `0x00B`–`0x017` | 13 |
| Active | `0x01A`–`0x119` | 256 | 2560 | `0x018`–`0x117` | 256 |
| Right border | `0x11A`–`0x127` | 14 | 140 | `0x118`–`0x125` | 14 |
| Front porch, right blank | `0x1D2`–`0x1D8` | 7 | 70 | `0x126`–`0x127`, then `0x1D2`–`0x1D8` | 9 |
| Horizontal sync | `0x1D9`–`0x1F2` | 26 | 260 | `0x1D9`–`0x1F2` | 26 |
| Back porch, left blank | `0x1F3`–`0x00B` | 25 | 250 | `0x1F3`–`0x00A` | 24 |
| Total | | 342 | 3420 | | 342 |

Every H32 pixel in this mode is 10 master clocks. There is no stretched sub-region.

In the die model the H32 picture starts at the same internal H as the H40 picture (`0x01A`), and the right border runs to the last count before the jump (`0x127`). Exodus puts the H32 picture two pixels earlier and its left border one pixel wider at the blank end (13 pixels from `0x00B`, against the die model's 14 from `0x00C`). Sync and the counter are the same in both. Three things favour the die model as the default. It reproduces Exodus's H40 table exactly, so its sampling and Exodus's capture line up. The slot schedule, and therefore every fetch, is at the same internal H in both modes up to slot 140, and the die model's write-to-DAC delay is two pixels in both modes. And the H32 X column (E1 at X = −3), which is itself die-derived, needs an H32 active start of `0x01A`. With Exodus's `0x018`, the same delay would put every H32 dot two pixels to the right (E1 at X = −1). Kabuto measured only H40 here. He wrote that H32 is "probably alike" (13 + 14 border pixels), which is a guess, not a measurement. Confidence: `hw-measured` (die analysis) for the die rows, contradicted by Exodus's `hw-measured` table. **Divergence**, [U-0304](../../unknowns/U-0304-md-vdp-h32-picture-position.md).

### Horizontal counter

Internal H is 9 bits, one tick per pixel, along the ranges above. After the last value of the first range it jumps to the first value of the blanking range. It does not pass through the values in the hole.

External H, returned in the low byte of `$C00008`, is internal H shifted right by 1 (the top 8 of the 9 bits). Most values dwell for two pixels. In H40 the value at each end of the hole dwells for one pixel: external `0xB6` is only internal `0x16C`, and external `0xE4` is only internal `0x1C9`. H32 has no single-pixel values. There are 211 distinct external values in an H40 line and 171 in an H32 line. There are 210 H40 slots and 171 H32 slots. Do not equate "one external-H step" with "one slot" on H40 across the jump.

Events, internal H, Exodus logic analyser (`hw-measured`). The external value a CPU read observes is the shifted value; where Exodus notes a half-pixel, the status bit changes between the two pixels that share an external value, so a CPU read of the external counter cannot see the half.

| event | H32 internal transition | H40 internal transition |
|---|---|---|
| H blank set in status | `0x125` → `0x126` | `0x165` → `0x166`, and the capture says the flag is at `0x166.5` |
| H blank clear in status | `0x009` → `0x00A` | `0x00A` → `0x00B`, and the capture says the flag clears at `0x00B.5` |
| V counter increments | `0x109` → `0x10A` | `0x149` → `0x14A` |
| Horizontal interrupt flagged on the IPL pins | same cycle as the V increment | same cycle as the V increment |
| Vertical interrupt flagged on the IPL pins | `0x000` → `0x001` | `0x000` → `0x001` |
| Odd flag toggles | `0x001` → `0x002` | `0x001` → `0x002` |

The die model agrees with this table in both modes (Nuked-MD sim, 2026-11-30): the H blank status bit sets on `0x125`→`0x126` (H32) and `0x165`→`0x166` (H40) and clears on `0x009`→`0x00A` and `0x00A`→`0x00B`, within the half-pixel Exodus notes for H40. HSYNC is low on `0x1D9`–`0x1F2` (H32) and `0x1CD`–`0x1EC` (H40). The counter jumps `0x127`→`0x1D2` and `0x16C`→`0x1C9`. The H blank bit is therefore set two pixels (H32) or one to two pixels (H40) before the right border stops leaving the DAC, and cleared a pixel or two before the left border starts. The flag and the picture are separate signals.

Kabuto's external-counter statement of the same events: V increments when external H goes `0x84`→`0x85` (H32) or `0xA4`→`0xA5` (H40); H blank sets on `0x92`→`0x93` or `0xB2`→`0xB3`; H blank clears on `0x04`→`0x05` or `0x05`→`0x06`. Those match the shift of the internal transitions, with the H40 clear landing on the external step `0x05`→`0x06` because the internal clear is at `0x00B.5`.

### H40 external H counter, one row per value the CPU can read

| pixel | internal H (9-bit) | external H (port, 8-bit) | pixels this value dwells |
|---:|---:|---:|---:|
| 0 | `0x000`–`0x001` | `0x00` | 2 |
| 2 | `0x002`–`0x003` | `0x01` | 2 |
| 4 | `0x004`–`0x005` | `0x02` | 2 |
| 6 | `0x006`–`0x007` | `0x03` | 2 |
| 8 | `0x008`–`0x009` | `0x04` | 2 |
| 10 | `0x00a`–`0x00b` | `0x05` | 2 |
| 12 | `0x00c`–`0x00d` | `0x06` | 2 |
| 14 | `0x00e`–`0x00f` | `0x07` | 2 |
| 16 | `0x010`–`0x011` | `0x08` | 2 |
| 18 | `0x012`–`0x013` | `0x09` | 2 |
| 20 | `0x014`–`0x015` | `0x0a` | 2 |
| 22 | `0x016`–`0x017` | `0x0b` | 2 |
| 24 | `0x018`–`0x019` | `0x0c` | 2 |
| 26 | `0x01a`–`0x01b` | `0x0d` | 2 |
| 28 | `0x01c`–`0x01d` | `0x0e` | 2 |
| 30 | `0x01e`–`0x01f` | `0x0f` | 2 |
| 32 | `0x020`–`0x021` | `0x10` | 2 |
| 34 | `0x022`–`0x023` | `0x11` | 2 |
| 36 | `0x024`–`0x025` | `0x12` | 2 |
| 38 | `0x026`–`0x027` | `0x13` | 2 |
| 40 | `0x028`–`0x029` | `0x14` | 2 |
| 42 | `0x02a`–`0x02b` | `0x15` | 2 |
| 44 | `0x02c`–`0x02d` | `0x16` | 2 |
| 46 | `0x02e`–`0x02f` | `0x17` | 2 |
| 48 | `0x030`–`0x031` | `0x18` | 2 |
| 50 | `0x032`–`0x033` | `0x19` | 2 |
| 52 | `0x034`–`0x035` | `0x1a` | 2 |
| 54 | `0x036`–`0x037` | `0x1b` | 2 |
| 56 | `0x038`–`0x039` | `0x1c` | 2 |
| 58 | `0x03a`–`0x03b` | `0x1d` | 2 |
| 60 | `0x03c`–`0x03d` | `0x1e` | 2 |
| 62 | `0x03e`–`0x03f` | `0x1f` | 2 |
| 64 | `0x040`–`0x041` | `0x20` | 2 |
| 66 | `0x042`–`0x043` | `0x21` | 2 |
| 68 | `0x044`–`0x045` | `0x22` | 2 |
| 70 | `0x046`–`0x047` | `0x23` | 2 |
| 72 | `0x048`–`0x049` | `0x24` | 2 |
| 74 | `0x04a`–`0x04b` | `0x25` | 2 |
| 76 | `0x04c`–`0x04d` | `0x26` | 2 |
| 78 | `0x04e`–`0x04f` | `0x27` | 2 |
| 80 | `0x050`–`0x051` | `0x28` | 2 |
| 82 | `0x052`–`0x053` | `0x29` | 2 |
| 84 | `0x054`–`0x055` | `0x2a` | 2 |
| 86 | `0x056`–`0x057` | `0x2b` | 2 |
| 88 | `0x058`–`0x059` | `0x2c` | 2 |
| 90 | `0x05a`–`0x05b` | `0x2d` | 2 |
| 92 | `0x05c`–`0x05d` | `0x2e` | 2 |
| 94 | `0x05e`–`0x05f` | `0x2f` | 2 |
| 96 | `0x060`–`0x061` | `0x30` | 2 |
| 98 | `0x062`–`0x063` | `0x31` | 2 |
| 100 | `0x064`–`0x065` | `0x32` | 2 |
| 102 | `0x066`–`0x067` | `0x33` | 2 |
| 104 | `0x068`–`0x069` | `0x34` | 2 |
| 106 | `0x06a`–`0x06b` | `0x35` | 2 |
| 108 | `0x06c`–`0x06d` | `0x36` | 2 |
| 110 | `0x06e`–`0x06f` | `0x37` | 2 |
| 112 | `0x070`–`0x071` | `0x38` | 2 |
| 114 | `0x072`–`0x073` | `0x39` | 2 |
| 116 | `0x074`–`0x075` | `0x3a` | 2 |
| 118 | `0x076`–`0x077` | `0x3b` | 2 |
| 120 | `0x078`–`0x079` | `0x3c` | 2 |
| 122 | `0x07a`–`0x07b` | `0x3d` | 2 |
| 124 | `0x07c`–`0x07d` | `0x3e` | 2 |
| 126 | `0x07e`–`0x07f` | `0x3f` | 2 |
| 128 | `0x080`–`0x081` | `0x40` | 2 |
| 130 | `0x082`–`0x083` | `0x41` | 2 |
| 132 | `0x084`–`0x085` | `0x42` | 2 |
| 134 | `0x086`–`0x087` | `0x43` | 2 |
| 136 | `0x088`–`0x089` | `0x44` | 2 |
| 138 | `0x08a`–`0x08b` | `0x45` | 2 |
| 140 | `0x08c`–`0x08d` | `0x46` | 2 |
| 142 | `0x08e`–`0x08f` | `0x47` | 2 |
| 144 | `0x090`–`0x091` | `0x48` | 2 |
| 146 | `0x092`–`0x093` | `0x49` | 2 |
| 148 | `0x094`–`0x095` | `0x4a` | 2 |
| 150 | `0x096`–`0x097` | `0x4b` | 2 |
| 152 | `0x098`–`0x099` | `0x4c` | 2 |
| 154 | `0x09a`–`0x09b` | `0x4d` | 2 |
| 156 | `0x09c`–`0x09d` | `0x4e` | 2 |
| 158 | `0x09e`–`0x09f` | `0x4f` | 2 |
| 160 | `0x0a0`–`0x0a1` | `0x50` | 2 |
| 162 | `0x0a2`–`0x0a3` | `0x51` | 2 |
| 164 | `0x0a4`–`0x0a5` | `0x52` | 2 |
| 166 | `0x0a6`–`0x0a7` | `0x53` | 2 |
| 168 | `0x0a8`–`0x0a9` | `0x54` | 2 |
| 170 | `0x0aa`–`0x0ab` | `0x55` | 2 |
| 172 | `0x0ac`–`0x0ad` | `0x56` | 2 |
| 174 | `0x0ae`–`0x0af` | `0x57` | 2 |
| 176 | `0x0b0`–`0x0b1` | `0x58` | 2 |
| 178 | `0x0b2`–`0x0b3` | `0x59` | 2 |
| 180 | `0x0b4`–`0x0b5` | `0x5a` | 2 |
| 182 | `0x0b6`–`0x0b7` | `0x5b` | 2 |
| 184 | `0x0b8`–`0x0b9` | `0x5c` | 2 |
| 186 | `0x0ba`–`0x0bb` | `0x5d` | 2 |
| 188 | `0x0bc`–`0x0bd` | `0x5e` | 2 |
| 190 | `0x0be`–`0x0bf` | `0x5f` | 2 |
| 192 | `0x0c0`–`0x0c1` | `0x60` | 2 |
| 194 | `0x0c2`–`0x0c3` | `0x61` | 2 |
| 196 | `0x0c4`–`0x0c5` | `0x62` | 2 |
| 198 | `0x0c6`–`0x0c7` | `0x63` | 2 |
| 200 | `0x0c8`–`0x0c9` | `0x64` | 2 |
| 202 | `0x0ca`–`0x0cb` | `0x65` | 2 |
| 204 | `0x0cc`–`0x0cd` | `0x66` | 2 |
| 206 | `0x0ce`–`0x0cf` | `0x67` | 2 |
| 208 | `0x0d0`–`0x0d1` | `0x68` | 2 |
| 210 | `0x0d2`–`0x0d3` | `0x69` | 2 |
| 212 | `0x0d4`–`0x0d5` | `0x6a` | 2 |
| 214 | `0x0d6`–`0x0d7` | `0x6b` | 2 |
| 216 | `0x0d8`–`0x0d9` | `0x6c` | 2 |
| 218 | `0x0da`–`0x0db` | `0x6d` | 2 |
| 220 | `0x0dc`–`0x0dd` | `0x6e` | 2 |
| 222 | `0x0de`–`0x0df` | `0x6f` | 2 |
| 224 | `0x0e0`–`0x0e1` | `0x70` | 2 |
| 226 | `0x0e2`–`0x0e3` | `0x71` | 2 |
| 228 | `0x0e4`–`0x0e5` | `0x72` | 2 |
| 230 | `0x0e6`–`0x0e7` | `0x73` | 2 |
| 232 | `0x0e8`–`0x0e9` | `0x74` | 2 |
| 234 | `0x0ea`–`0x0eb` | `0x75` | 2 |
| 236 | `0x0ec`–`0x0ed` | `0x76` | 2 |
| 238 | `0x0ee`–`0x0ef` | `0x77` | 2 |
| 240 | `0x0f0`–`0x0f1` | `0x78` | 2 |
| 242 | `0x0f2`–`0x0f3` | `0x79` | 2 |
| 244 | `0x0f4`–`0x0f5` | `0x7a` | 2 |
| 246 | `0x0f6`–`0x0f7` | `0x7b` | 2 |
| 248 | `0x0f8`–`0x0f9` | `0x7c` | 2 |
| 250 | `0x0fa`–`0x0fb` | `0x7d` | 2 |
| 252 | `0x0fc`–`0x0fd` | `0x7e` | 2 |
| 254 | `0x0fe`–`0x0ff` | `0x7f` | 2 |
| 256 | `0x100`–`0x101` | `0x80` | 2 |
| 258 | `0x102`–`0x103` | `0x81` | 2 |
| 260 | `0x104`–`0x105` | `0x82` | 2 |
| 262 | `0x106`–`0x107` | `0x83` | 2 |
| 264 | `0x108`–`0x109` | `0x84` | 2 |
| 266 | `0x10a`–`0x10b` | `0x85` | 2 |
| 268 | `0x10c`–`0x10d` | `0x86` | 2 |
| 270 | `0x10e`–`0x10f` | `0x87` | 2 |
| 272 | `0x110`–`0x111` | `0x88` | 2 |
| 274 | `0x112`–`0x113` | `0x89` | 2 |
| 276 | `0x114`–`0x115` | `0x8a` | 2 |
| 278 | `0x116`–`0x117` | `0x8b` | 2 |
| 280 | `0x118`–`0x119` | `0x8c` | 2 |
| 282 | `0x11a`–`0x11b` | `0x8d` | 2 |
| 284 | `0x11c`–`0x11d` | `0x8e` | 2 |
| 286 | `0x11e`–`0x11f` | `0x8f` | 2 |
| 288 | `0x120`–`0x121` | `0x90` | 2 |
| 290 | `0x122`–`0x123` | `0x91` | 2 |
| 292 | `0x124`–`0x125` | `0x92` | 2 |
| 294 | `0x126`–`0x127` | `0x93` | 2 |
| 296 | `0x128`–`0x129` | `0x94` | 2 |
| 298 | `0x12a`–`0x12b` | `0x95` | 2 |
| 300 | `0x12c`–`0x12d` | `0x96` | 2 |
| 302 | `0x12e`–`0x12f` | `0x97` | 2 |
| 304 | `0x130`–`0x131` | `0x98` | 2 |
| 306 | `0x132`–`0x133` | `0x99` | 2 |
| 308 | `0x134`–`0x135` | `0x9a` | 2 |
| 310 | `0x136`–`0x137` | `0x9b` | 2 |
| 312 | `0x138`–`0x139` | `0x9c` | 2 |
| 314 | `0x13a`–`0x13b` | `0x9d` | 2 |
| 316 | `0x13c`–`0x13d` | `0x9e` | 2 |
| 318 | `0x13e`–`0x13f` | `0x9f` | 2 |
| 320 | `0x140`–`0x141` | `0xa0` | 2 |
| 322 | `0x142`–`0x143` | `0xa1` | 2 |
| 324 | `0x144`–`0x145` | `0xa2` | 2 |
| 326 | `0x146`–`0x147` | `0xa3` | 2 |
| 328 | `0x148`–`0x149` | `0xa4` | 2 |
| 330 | `0x14a`–`0x14b` | `0xa5` | 2 |
| 332 | `0x14c`–`0x14d` | `0xa6` | 2 |
| 334 | `0x14e`–`0x14f` | `0xa7` | 2 |
| 336 | `0x150`–`0x151` | `0xa8` | 2 |
| 338 | `0x152`–`0x153` | `0xa9` | 2 |
| 340 | `0x154`–`0x155` | `0xaa` | 2 |
| 342 | `0x156`–`0x157` | `0xab` | 2 |
| 344 | `0x158`–`0x159` | `0xac` | 2 |
| 346 | `0x15a`–`0x15b` | `0xad` | 2 |
| 348 | `0x15c`–`0x15d` | `0xae` | 2 |
| 350 | `0x15e`–`0x15f` | `0xaf` | 2 |
| 352 | `0x160`–`0x161` | `0xb0` | 2 |
| 354 | `0x162`–`0x163` | `0xb1` | 2 |
| 356 | `0x164`–`0x165` | `0xb2` | 2 |
| 358 | `0x166`–`0x167` | `0xb3` | 2 |
| 360 | `0x168`–`0x169` | `0xb4` | 2 |
| 362 | `0x16a`–`0x16b` | `0xb5` | 2 |
| 364 | `0x16c` | `0xb6` | 1 |
| 365 | `0x1c9` | `0xe4` | 1 |
| 366 | `0x1ca`–`0x1cb` | `0xe5` | 2 |
| 368 | `0x1cc`–`0x1cd` | `0xe6` | 2 |
| 370 | `0x1ce`–`0x1cf` | `0xe7` | 2 |
| 372 | `0x1d0`–`0x1d1` | `0xe8` | 2 |
| 374 | `0x1d2`–`0x1d3` | `0xe9` | 2 |
| 376 | `0x1d4`–`0x1d5` | `0xea` | 2 |
| 378 | `0x1d6`–`0x1d7` | `0xeb` | 2 |
| 380 | `0x1d8`–`0x1d9` | `0xec` | 2 |
| 382 | `0x1da`–`0x1db` | `0xed` | 2 |
| 384 | `0x1dc`–`0x1dd` | `0xee` | 2 |
| 386 | `0x1de`–`0x1df` | `0xef` | 2 |
| 388 | `0x1e0`–`0x1e1` | `0xf0` | 2 |
| 390 | `0x1e2`–`0x1e3` | `0xf1` | 2 |
| 392 | `0x1e4`–`0x1e5` | `0xf2` | 2 |
| 394 | `0x1e6`–`0x1e7` | `0xf3` | 2 |
| 396 | `0x1e8`–`0x1e9` | `0xf4` | 2 |
| 398 | `0x1ea`–`0x1eb` | `0xf5` | 2 |
| 400 | `0x1ec`–`0x1ed` | `0xf6` | 2 |
| 402 | `0x1ee`–`0x1ef` | `0xf7` | 2 |
| 404 | `0x1f0`–`0x1f1` | `0xf8` | 2 |
| 406 | `0x1f2`–`0x1f3` | `0xf9` | 2 |
| 408 | `0x1f4`–`0x1f5` | `0xfa` | 2 |
| 410 | `0x1f6`–`0x1f7` | `0xfb` | 2 |
| 412 | `0x1f8`–`0x1f9` | `0xfc` | 2 |
| 414 | `0x1fa`–`0x1fb` | `0xfd` | 2 |
| 416 | `0x1fc`–`0x1fd` | `0xfe` | 2 |
| 418 | `0x1fe`–`0x1ff` | `0xff` | 2 |


### H32 external H counter, one row per value the CPU can read

| pixel | internal H (9-bit) | external H (port, 8-bit) | pixels this value dwells |
|---:|---:|---:|---:|
| 0 | `0x000`–`0x001` | `0x00` | 2 |
| 2 | `0x002`–`0x003` | `0x01` | 2 |
| 4 | `0x004`–`0x005` | `0x02` | 2 |
| 6 | `0x006`–`0x007` | `0x03` | 2 |
| 8 | `0x008`–`0x009` | `0x04` | 2 |
| 10 | `0x00a`–`0x00b` | `0x05` | 2 |
| 12 | `0x00c`–`0x00d` | `0x06` | 2 |
| 14 | `0x00e`–`0x00f` | `0x07` | 2 |
| 16 | `0x010`–`0x011` | `0x08` | 2 |
| 18 | `0x012`–`0x013` | `0x09` | 2 |
| 20 | `0x014`–`0x015` | `0x0a` | 2 |
| 22 | `0x016`–`0x017` | `0x0b` | 2 |
| 24 | `0x018`–`0x019` | `0x0c` | 2 |
| 26 | `0x01a`–`0x01b` | `0x0d` | 2 |
| 28 | `0x01c`–`0x01d` | `0x0e` | 2 |
| 30 | `0x01e`–`0x01f` | `0x0f` | 2 |
| 32 | `0x020`–`0x021` | `0x10` | 2 |
| 34 | `0x022`–`0x023` | `0x11` | 2 |
| 36 | `0x024`–`0x025` | `0x12` | 2 |
| 38 | `0x026`–`0x027` | `0x13` | 2 |
| 40 | `0x028`–`0x029` | `0x14` | 2 |
| 42 | `0x02a`–`0x02b` | `0x15` | 2 |
| 44 | `0x02c`–`0x02d` | `0x16` | 2 |
| 46 | `0x02e`–`0x02f` | `0x17` | 2 |
| 48 | `0x030`–`0x031` | `0x18` | 2 |
| 50 | `0x032`–`0x033` | `0x19` | 2 |
| 52 | `0x034`–`0x035` | `0x1a` | 2 |
| 54 | `0x036`–`0x037` | `0x1b` | 2 |
| 56 | `0x038`–`0x039` | `0x1c` | 2 |
| 58 | `0x03a`–`0x03b` | `0x1d` | 2 |
| 60 | `0x03c`–`0x03d` | `0x1e` | 2 |
| 62 | `0x03e`–`0x03f` | `0x1f` | 2 |
| 64 | `0x040`–`0x041` | `0x20` | 2 |
| 66 | `0x042`–`0x043` | `0x21` | 2 |
| 68 | `0x044`–`0x045` | `0x22` | 2 |
| 70 | `0x046`–`0x047` | `0x23` | 2 |
| 72 | `0x048`–`0x049` | `0x24` | 2 |
| 74 | `0x04a`–`0x04b` | `0x25` | 2 |
| 76 | `0x04c`–`0x04d` | `0x26` | 2 |
| 78 | `0x04e`–`0x04f` | `0x27` | 2 |
| 80 | `0x050`–`0x051` | `0x28` | 2 |
| 82 | `0x052`–`0x053` | `0x29` | 2 |
| 84 | `0x054`–`0x055` | `0x2a` | 2 |
| 86 | `0x056`–`0x057` | `0x2b` | 2 |
| 88 | `0x058`–`0x059` | `0x2c` | 2 |
| 90 | `0x05a`–`0x05b` | `0x2d` | 2 |
| 92 | `0x05c`–`0x05d` | `0x2e` | 2 |
| 94 | `0x05e`–`0x05f` | `0x2f` | 2 |
| 96 | `0x060`–`0x061` | `0x30` | 2 |
| 98 | `0x062`–`0x063` | `0x31` | 2 |
| 100 | `0x064`–`0x065` | `0x32` | 2 |
| 102 | `0x066`–`0x067` | `0x33` | 2 |
| 104 | `0x068`–`0x069` | `0x34` | 2 |
| 106 | `0x06a`–`0x06b` | `0x35` | 2 |
| 108 | `0x06c`–`0x06d` | `0x36` | 2 |
| 110 | `0x06e`–`0x06f` | `0x37` | 2 |
| 112 | `0x070`–`0x071` | `0x38` | 2 |
| 114 | `0x072`–`0x073` | `0x39` | 2 |
| 116 | `0x074`–`0x075` | `0x3a` | 2 |
| 118 | `0x076`–`0x077` | `0x3b` | 2 |
| 120 | `0x078`–`0x079` | `0x3c` | 2 |
| 122 | `0x07a`–`0x07b` | `0x3d` | 2 |
| 124 | `0x07c`–`0x07d` | `0x3e` | 2 |
| 126 | `0x07e`–`0x07f` | `0x3f` | 2 |
| 128 | `0x080`–`0x081` | `0x40` | 2 |
| 130 | `0x082`–`0x083` | `0x41` | 2 |
| 132 | `0x084`–`0x085` | `0x42` | 2 |
| 134 | `0x086`–`0x087` | `0x43` | 2 |
| 136 | `0x088`–`0x089` | `0x44` | 2 |
| 138 | `0x08a`–`0x08b` | `0x45` | 2 |
| 140 | `0x08c`–`0x08d` | `0x46` | 2 |
| 142 | `0x08e`–`0x08f` | `0x47` | 2 |
| 144 | `0x090`–`0x091` | `0x48` | 2 |
| 146 | `0x092`–`0x093` | `0x49` | 2 |
| 148 | `0x094`–`0x095` | `0x4a` | 2 |
| 150 | `0x096`–`0x097` | `0x4b` | 2 |
| 152 | `0x098`–`0x099` | `0x4c` | 2 |
| 154 | `0x09a`–`0x09b` | `0x4d` | 2 |
| 156 | `0x09c`–`0x09d` | `0x4e` | 2 |
| 158 | `0x09e`–`0x09f` | `0x4f` | 2 |
| 160 | `0x0a0`–`0x0a1` | `0x50` | 2 |
| 162 | `0x0a2`–`0x0a3` | `0x51` | 2 |
| 164 | `0x0a4`–`0x0a5` | `0x52` | 2 |
| 166 | `0x0a6`–`0x0a7` | `0x53` | 2 |
| 168 | `0x0a8`–`0x0a9` | `0x54` | 2 |
| 170 | `0x0aa`–`0x0ab` | `0x55` | 2 |
| 172 | `0x0ac`–`0x0ad` | `0x56` | 2 |
| 174 | `0x0ae`–`0x0af` | `0x57` | 2 |
| 176 | `0x0b0`–`0x0b1` | `0x58` | 2 |
| 178 | `0x0b2`–`0x0b3` | `0x59` | 2 |
| 180 | `0x0b4`–`0x0b5` | `0x5a` | 2 |
| 182 | `0x0b6`–`0x0b7` | `0x5b` | 2 |
| 184 | `0x0b8`–`0x0b9` | `0x5c` | 2 |
| 186 | `0x0ba`–`0x0bb` | `0x5d` | 2 |
| 188 | `0x0bc`–`0x0bd` | `0x5e` | 2 |
| 190 | `0x0be`–`0x0bf` | `0x5f` | 2 |
| 192 | `0x0c0`–`0x0c1` | `0x60` | 2 |
| 194 | `0x0c2`–`0x0c3` | `0x61` | 2 |
| 196 | `0x0c4`–`0x0c5` | `0x62` | 2 |
| 198 | `0x0c6`–`0x0c7` | `0x63` | 2 |
| 200 | `0x0c8`–`0x0c9` | `0x64` | 2 |
| 202 | `0x0ca`–`0x0cb` | `0x65` | 2 |
| 204 | `0x0cc`–`0x0cd` | `0x66` | 2 |
| 206 | `0x0ce`–`0x0cf` | `0x67` | 2 |
| 208 | `0x0d0`–`0x0d1` | `0x68` | 2 |
| 210 | `0x0d2`–`0x0d3` | `0x69` | 2 |
| 212 | `0x0d4`–`0x0d5` | `0x6a` | 2 |
| 214 | `0x0d6`–`0x0d7` | `0x6b` | 2 |
| 216 | `0x0d8`–`0x0d9` | `0x6c` | 2 |
| 218 | `0x0da`–`0x0db` | `0x6d` | 2 |
| 220 | `0x0dc`–`0x0dd` | `0x6e` | 2 |
| 222 | `0x0de`–`0x0df` | `0x6f` | 2 |
| 224 | `0x0e0`–`0x0e1` | `0x70` | 2 |
| 226 | `0x0e2`–`0x0e3` | `0x71` | 2 |
| 228 | `0x0e4`–`0x0e5` | `0x72` | 2 |
| 230 | `0x0e6`–`0x0e7` | `0x73` | 2 |
| 232 | `0x0e8`–`0x0e9` | `0x74` | 2 |
| 234 | `0x0ea`–`0x0eb` | `0x75` | 2 |
| 236 | `0x0ec`–`0x0ed` | `0x76` | 2 |
| 238 | `0x0ee`–`0x0ef` | `0x77` | 2 |
| 240 | `0x0f0`–`0x0f1` | `0x78` | 2 |
| 242 | `0x0f2`–`0x0f3` | `0x79` | 2 |
| 244 | `0x0f4`–`0x0f5` | `0x7a` | 2 |
| 246 | `0x0f6`–`0x0f7` | `0x7b` | 2 |
| 248 | `0x0f8`–`0x0f9` | `0x7c` | 2 |
| 250 | `0x0fa`–`0x0fb` | `0x7d` | 2 |
| 252 | `0x0fc`–`0x0fd` | `0x7e` | 2 |
| 254 | `0x0fe`–`0x0ff` | `0x7f` | 2 |
| 256 | `0x100`–`0x101` | `0x80` | 2 |
| 258 | `0x102`–`0x103` | `0x81` | 2 |
| 260 | `0x104`–`0x105` | `0x82` | 2 |
| 262 | `0x106`–`0x107` | `0x83` | 2 |
| 264 | `0x108`–`0x109` | `0x84` | 2 |
| 266 | `0x10a`–`0x10b` | `0x85` | 2 |
| 268 | `0x10c`–`0x10d` | `0x86` | 2 |
| 270 | `0x10e`–`0x10f` | `0x87` | 2 |
| 272 | `0x110`–`0x111` | `0x88` | 2 |
| 274 | `0x112`–`0x113` | `0x89` | 2 |
| 276 | `0x114`–`0x115` | `0x8a` | 2 |
| 278 | `0x116`–`0x117` | `0x8b` | 2 |
| 280 | `0x118`–`0x119` | `0x8c` | 2 |
| 282 | `0x11a`–`0x11b` | `0x8d` | 2 |
| 284 | `0x11c`–`0x11d` | `0x8e` | 2 |
| 286 | `0x11e`–`0x11f` | `0x8f` | 2 |
| 288 | `0x120`–`0x121` | `0x90` | 2 |
| 290 | `0x122`–`0x123` | `0x91` | 2 |
| 292 | `0x124`–`0x125` | `0x92` | 2 |
| 294 | `0x126`–`0x127` | `0x93` | 2 |
| 296 | `0x1d2`–`0x1d3` | `0xe9` | 2 |
| 298 | `0x1d4`–`0x1d5` | `0xea` | 2 |
| 300 | `0x1d6`–`0x1d7` | `0xeb` | 2 |
| 302 | `0x1d8`–`0x1d9` | `0xec` | 2 |
| 304 | `0x1da`–`0x1db` | `0xed` | 2 |
| 306 | `0x1dc`–`0x1dd` | `0xee` | 2 |
| 308 | `0x1de`–`0x1df` | `0xef` | 2 |
| 310 | `0x1e0`–`0x1e1` | `0xf0` | 2 |
| 312 | `0x1e2`–`0x1e3` | `0xf1` | 2 |
| 314 | `0x1e4`–`0x1e5` | `0xf2` | 2 |
| 316 | `0x1e6`–`0x1e7` | `0xf3` | 2 |
| 318 | `0x1e8`–`0x1e9` | `0xf4` | 2 |
| 320 | `0x1ea`–`0x1eb` | `0xf5` | 2 |
| 322 | `0x1ec`–`0x1ed` | `0xf6` | 2 |
| 324 | `0x1ee`–`0x1ef` | `0xf7` | 2 |
| 326 | `0x1f0`–`0x1f1` | `0xf8` | 2 |
| 328 | `0x1f2`–`0x1f3` | `0xf9` | 2 |
| 330 | `0x1f4`–`0x1f5` | `0xfa` | 2 |
| 332 | `0x1f6`–`0x1f7` | `0xfb` | 2 |
| 334 | `0x1f8`–`0x1f9` | `0xfc` | 2 |
| 336 | `0x1fa`–`0x1fb` | `0xfd` | 2 |
| 338 | `0x1fc`–`0x1fd` | `0xfe` | 2 |
| 340 | `0x1fe`–`0x1ff` | `0xff` | 2 |


### Vertical counter

Internal V is 9 bits. It increments by 1 when internal H takes the V-increment transition in the table above, except when the current value is the end of a range below, in which case the next line's value is the start of the following range (the jump).

External V is the high byte of `$C00008`. The mapping depends on interlace (Exodus, and the same packing is what BlastEm returns):

| mode (`$0C` bits 2–1) | external bit i (i = 1..7) | external bit 0 |
|---|---|---|
| 00 progressive | internal bit i | internal bit 0 |
| 01 interlace | internal bit i | internal bit 8 |
| 11 interlace double | internal bit (i−1), after the internal value has been shifted left by 1 | internal bit 8 of that shifted value |

Mode `10` has no mapping in either source. `unknown`.

Active picture, borders and sync, non-interlace. Line counts are Exodus, and they match Kabuto's frame sizes (NTSC 262, PAL 313; V30 steals 16 active lines from the borders, 8 from each side, in Kabuto's picture-size note).

NTSC, V28:

| section | internal V | lines |
|---|---|---:|
| Active | `0x000`–`0x0DF` | 224 |
| Bottom border | `0x0E0`–`0x0E7` | 8 |
| Bottom blank | `0x0E8`–`0x0EA` | 3 |
| Vertical sync | `0x1E5`–`0x1E7` | 3 |
| Top blank | `0x1E8`–`0x1F4` | 13 |
| Top border | `0x1F5`–`0x1FF` | 11 |
| Total | | 262 |

The jump is from `0x0EA` to `0x1E5`.

NTSC, V30: the counter runs `0x000`–`0x1FF` with no jump (512 values). Kabuto and Exodus agree on that progression. Kabuto also describes a stable picture whose active area grew by 8 lines at each border, which is a 262-line frame with 240 active lines. Exodus says no border, blanking or sync is generated, only 240 lines are sent, and the rendered row loses lock with the counter, and Exodus marks that desync as not confirmed on hardware. **Die model (2026-11-30):** with NTSC V30 selected and the display on, the counter runs `0x000`–`0x1FF` with no jump, the VSYNC output is never asserted, and no line is blanked. Lines `0x000`–`0x0EF` draw the planes, and lines `0x0F0`–`0x1FF` (272 lines) output the backdrop as border. In V28 the same model blanks exactly `0x0E8`–`0x0EA`, `0x1E5`–`0x1F4` and asserts VSYNC on `0x1E5`–`0x1E7`, as the table above says. Nuked-MD sim; `hw-measured` by die analysis for the VDP outputs. So the VDP side is Exodus's model: a 512-line raster with no vertical sync and no vertical blanking. What a television then shows, and whether Kabuto's stable 262-line picture comes from the set or from a board circuit, is analogue and stays in [U-0100](../../unknowns/U-0100-md-vdp-ntsc-v30-picture.md). V blank sets when the counter goes `0x0EF`→`0x0F0` and clears on `0x1FE`→`0x1FF`, by the same rule as PAL V30. Do not invent a 262-line jump that neither source shows.

The interrupt period is not part of that unknown. V blank, and therefore the vertical interrupt, is set on `0x0EF`→`0x0F0` and the counter is 512 lines long, so the pending bit is raised once per 512 lines. The NTSC line rate is 53 693 175 / 3420 ≈ 15 700.34 Hz, and 15 700.34 / 512 ≈ 30.66 Hz. An implementation must not emit a 59.92 Hz vertical interrupt in NTSC V30. Exodus states the slower rate explicitly and separately from the unconfirmed picture. The picture desync stays `unknown`. The half-rate interrupt is a consequence of the counter (`hw-measured` for the counter, so the period follows).

PAL, V28:

| section | internal V | lines |
|---|---|---:|
| Active | `0x000`–`0x0DF` | 224 |
| Bottom border | `0x0E0`–`0x0FF` | 32 |
| Bottom blank | `0x100`–`0x102` | 3 |
| Vertical sync | `0x1CA`–`0x1CC` | 3 |
| Top blank | `0x1CD`–`0x1D9` | 13 |
| Top border | `0x1DA`–`0x1FF` | 38 |
| Total | | 313 |

Jump from `0x102` to `0x1CA`.

PAL, V30:

| section | internal V | lines |
|---|---|---:|
| Active | `0x000`–`0x0EF` | 240 |
| Bottom border | `0x0F0`–`0x107` | 24 |
| Bottom blank | `0x108`–`0x10A` | 3 |
| Vertical sync | `0x1D2`–`0x1D4` | 3 |
| Top blank | `0x1D5`–`0x1E1` | 13 |
| Top border | `0x1E2`–`0x1FF` | 30 |
| Total | | 313 |

Jump from `0x10A` to `0x1D2`.

Interlace changes the jump. NTSC V28 is agreed. PAL is not, and the even-field jumps in the previous draft of this table were the non-interlace jumps.

NTSC V28, both cores that model it and Exodus: even field jumps `0x0EA` → `0x1E5` (262 lines). Odd field inserts `0x1E4` and then runs `0x1E5` onward (263 lines). Exodus uses the same active-scan maximum for interlace and non-interlace on NTSC. `hw-measured` for the 262/263 pair via Kabuto's frame size plus the Exodus capture table. Implement this.

PAL, two models, neither confirmed on a console:

| mode | Exodus, odd flag clear | Exodus, odd flag set | BlastEm and ares |
|---|---|---|---|
| PAL V28 | active maximum `0x101`, jump to `0x1CA`. 312 lines. The non-interlace jump is `0x102` → `0x1CA` (313). | one line at `0x1C9`, then `0x1CA`–`0x1FF`. 313 lines. | always the non-interlace jump. 313 lines on both fields. ares `frameHeight` is 313. |
| PAL V30 | active maximum `0x109`, jump to `0x1D2`. 312 lines. Non-interlace is `0x10A` → `0x1D2` (313). | one line at `0x1D1`, then `0x1D2`–`0x1FF`. 313 lines. | always 313. |

Exodus stores `linesPerFrame` as 313 even for the interlace rows, and the 312 comes from subtracting one from the active-scan maximum. The author left a TODO: confirm that subtraction, which is applied for PAL interlace and not for NTSC. A 625-line PAL television frame is 312+313, so both fields cannot be 313 if the frame is standard, but that is not a measurement of this VDP. Do not treat 312/313 as `hw-measured` or as `consensus`. Confidence: `single-source` for the Exodus model, `single-source` for "always 313", `unknown` which one the silicon does. The test ROM counts internal-V steps per field on a PAL console in interlace mode 1 and mode 2.

NTSC V30 has no jump on either field. Exodus uses the same 512-count settings for both. The half-rate interrupt above still applies.

V blank flag in the status register:

| | set, counter transition | clear |
|---|---|---|
| V28, both regions | `0x0DF` → `0x0E0` | `0x1FE` → `0x1FF` |
| V30, both regions | `0x0EF` → `0x0F0` | `0x1FE` → `0x1FF` |

The odd flag (status bit 4) toggles on the H transition in the horizontal-event table, on the line whose V counter is `0x0E0` (V28) or `0x0F0` (V30). It is only meaningful in an interlace mode. Kabuto's "F flag" row is this same line: external H `0x00`→`0x01` while V is `0xE0` or `0xF0`.

V sync asserted / cleared (Exodus): NTSC V28 `0x0E7`→`0x0E8` and `0x1F4`→`0x1F5`. PAL V28 `0x0FF`→`0x100` and `0x1D9`→`0x1DA`. PAL V30 `0x107`→`0x108` and `0x1E1`→`0x1E2`. NTSC V30: Exodus says never. That "never" sits inside the unconfirmed NTSC-V30 picture model.

#### Opening the vertical border

If software selects V30 on an active line and returns to V28 after line 224 and before line 240, the VDP misses the border-start test and keeps the display active through the border. V blank still runs, so the frame stays locked. One VDP cycle of V28 during line 224, or of V30 during line 240, is enough to start the border; the test is continuous, not once per line. The trick works on NTSC and yields 243 active lines. Sprites and horizontal scroll keep working; only the low 8 bits of the line are used for the horizontal-scroll lookup. Planes that are 1024 pixels tall are vertically wrong in the opened border, because the plane line counter is 9 bits and line 511 (the internal value on the line before the first active line) aliases by 512. Horizontal interrupts are not reloaded at the start of the frame while the border is held open. Kabuto, `hw-measured`.

### Interrupts

Levels, official (Genesis Software Manual): vertical is 68000 auto-vector level 6, horizontal is level 4, external is level 2. Each is masked by its enable bit (`$01` bit 5, `$00` bit 4, `$0B` bit 3). A level is the OR of "pending and enabled". Acknowledging the level clears the pending bit.

Vertical pending is set on the first vertical-blank line, at the H position in the horizontal-event table (internal H `0x000`→`0x001`). The status bit (bit 7) becomes 1 at that same transition, not when the CPU services it. This is distinct from the vertical-blank latch entering V `0x0E0`/`0x0F0` at the earlier V-counter increment (`0x149`→`0x14A` H40, `0x109`→`0x10A` H32). Those two anchors must not be collapsed into one debugger event. This clarification combines the existing Vertical counter table and claims 11 and 15; it adds no new measurement or confidence upgrade.

Exodus's 2012-11-02 capture measured the IPL pins in **serial-clock cycles**, not 68000 clocks. The header says 28 SC (H32) and 40 SC (H40) between HSYNC cleared and VINT flagged. Those counts are the distance from the HSYNC-clear transition to this same `0x000`→`0x001` transition. They are not a second delay to add on top of it.

| | H32 | H40, Mega Drive EDCLK (RS0 set) |
|---|---|---|
| HSYNC clears on entry to | `0x1F3` | `0x1ED` |
| VINT flagged on entry to | `0x001` | `0x001` |
| Pixels in between (the pixel HSYNC just entered, through `0x000`) | 14, all at 10 master clocks | 1 at 10 master clocks (`0x1ED`, still MCLK/5) then 19 at 8 (`0x1EE`–`0x000`) |
| Serial clocks | 14 × 2 = 28 | 20 × 2 = 40 |
| Master clocks | 140 | 10 + 152 = 162 |
| 68000 clocks (master / 7) | 20 exactly | 162/7 ≈ 23.14 |

H40 is 162 master clocks, not 160. A uniform MCLK/4 across all 20 pixels would be 160 and would miss the one stretched pixel at `0x1ED` (Exodus front-porch row: that pixel is 2 EDCLK ticks at MCLK/5). Implementing 28 and 40 as 68000 clocks delays the interrupt by 56 master clocks (H32) or about 118 (H40). ares raises the pin 2 (H32) or 3 (H40) of its own H steps after hcounter hits 0, which it describes as about 4–6 pixels. That is a different quantity from the Exodus SC offset. Do not mix them. The H position of the pending bit stays `0x000`→`0x001`.

Horizontal: an 8-bit counter. On each line, at the V-increment H position, if the line is one that decrements, the counter decrements. If it decrements from 0, horizontal-pending is set and the counter is loaded from register `$0A`. So `$0A` = 0 fires every such line, 1 fires every second line, and so on. The manual's "just before the line" matches this: the interrupt is for the *next* line's scroll and registers; the line it fires on is already being fetched.

While the line is in vertical blank, the counter is reloaded from `$0A` and does not decrement and does not set pending. ares does this when its vblank flag is set. BlastEm does it whenever the line state is not ACTIVE. Exodus does it when the hint-advance V counter is greater than `vblankSetPoint`, and otherwise decrements or, at 0, reloads and sets pending. The effect (reload, no decrement, no pending, so the next frame's first active lines obey `$0A`) is `consensus`. The exact boundary — active-versus-not, vblank flag, or `> vblankSetPoint`, and what the border lines do — is `unknown`. Implement the reload on every line that is not an active picture line and not the `0x1FF` prefetch line. The test ROM sweeps `$0A` and records which lines actually fire.

While the vertical border is held open by the V28/V30 trick, this reload does not happen at the top of the frame. Kabuto.

External: pending is set by the peripheral HL/TH falling edge when IE2 is enabled. The same edge latches HV if register `$00` bit 1 is set. Acknowledge (level 2) clears pending. Gun timing is `U-0014`.

Acknowledge quirk: if horizontal and vertical are both pending, ares clears the vertical pending bit on a level-4 acknowledge instead of the horizontal one. The comment names Fatal Rewind as the software that requires it. `single-source`. Listed as a new unknown because one core's comment is not a measurement.

Horizontal interrupt flagged versus horizontal sync, same Exodus capture, again in serial clocks: 74 SC (H32) and 78 SC (H40) between the IPL flag and HSYNC asserted. The flag is the V-increment transition (`0x109`→`0x10A` H32, `0x149`→`0x14A` H40). HSYNC is asserted on entry to `0x1D9` (H32) or `0x1CD` (H40).

H32 spends 37 pixels in that span: `0x10A`–`0x127` (30) and `0x1D2`–`0x1D8` (7), the counter having jumped the hole. Every H32 pixel is 10 master clocks, so 74 SC = 370 master clocks = 370/7 ≈ 52.86 68000 clocks. H40 spends 39 pixels: `0x14A`–`0x16C` (35) and `0x1C9`–`0x1CC` (4). Sync starts at `0x1CD`, so all 39 are 8 master clocks: 78 SC = 312 master clocks = 312/7 ≈ 44.57 68000 clocks. The SC count is that distance. It is not 74 or 78 68000 clocks, and it is not an extra delay past the V-increment.

### Status register

Read of `$C00004` / `$C00006`. Bits 15–10 are not driven by the VDP; they are the bus residue described above.

| bit | name | 1 means |
|---|---|---|
| 0 | PAL | This VDP is the PAL build. Latched from the region pin, not from a register. |
| 1 | DMA | A DMA is pending or running (the CD5 flag is set). Clears when the length count hits 0. |
| 2 | HBL | Horizontal blank, between the set and clear transitions above. |
| 3 | VBL | Vertical blank, between the set and clear transitions above, **or the display is disabled**. See below. |
| 4 | ODD | Odd interlace field. See the toggle point. |
| 5 | COL | Two non-zero sprite pixels overlapped since the last status read. |
| 6 | SOVR | The per-line sprite *count* cap (16 in H32, 20 in H40) was exceeded since the last status read. The pixel cap is a separate question; see below. |
| 7 | VINT | Vertical interrupt is pending. |
| 8 | FULL | FIFO cannot take another word. |
| 9 | EMPT | FIFO has no word waiting. |
| 15–10 | — | Bus residue. |

Reading status clears COL, SOVR, and the command latch. The latch clear is `consensus` (ares, BlastEm, Genesis Plus GX, Exodus). See [Command port](#command-port).

The manual's SOVR sentence says "over 17 sprites in 32-cell mode and over 21 in 40-cell mode". The count caps the hardware enforces are 16 and 20 sprites. The manual is counting the sprite that does *not* fit (the 17th, the 21st). The pixel caps are 256 and 320. `official` for the bit's existence. `hw-measured` (Nemesis sprite tests, Kabuto's phase-1 limit) for the numbers 16/20 and 256/320.

**Which cap sets SOVR.** The count cap does. Genesis Plus GX sets the bit when the Y/size scan's count reaches the per-line maximum (16 or 20) and then stops the scan. The walk bound (64 or 80) is a separate limit and is not this flag. Exodus separates a sprite-overflow flag from a dot-overflow flag and leaves a TODO asking whether the status bit is the count, the dots, or both. ares has the flag and clears it on status read and on power, and no site in the tree sets it; that is an ares gap, not evidence against the count cap. Implement "count cap sets SOVR" (`consensus`, and the manual's 17/21 wording agrees). Whether the pixel cap also sets it is `unknown`. The Nemesis sprite ROM is the oracle. Do not set SOVR on a pixel-cap drop until that ROM says so.

**Display disabled and bit 3.** Implement bit 3 as vertical-blank OR display-disabled. Four cores do this, and it is not an ares-only behaviour:

- Exodus ORs the flag with "display not enabled", and the comment says hardware tests confirmed the flag is forced set whenever the display is disabled (`S315-5313_General.cpp` around the vblank update, re-read at `08f388f77040`).
- ares reports `vblank() || !displayEnable()` at `io.cpp:157`, and the same line is in upstream `ares@1875ec6`. Its `displayEnable()` is the latched bit AND NOT vblank, so the expression is "vblank, or the display-enable latch is clear".
- BlastEm sets bit 3 when the line is not active or the display-enable bit is clear.
- Genesis Plus GX ORs bit 3 when register `$01` bit 6 is clear, immediately, on top of the ordinary vblank bit.

The manual describes bit 3 as vertical blank and does not mention the force. MAME's `315_5313` was not in the local tree and was not re-read; `U-0001` records an older claim that MAME does not force the bit. That claim is unreconfirmed here. Confidence of the force itself: the Exodus author attributes it to hardware tests (`hw-measured` as reported, not re-run here) and the other three cores agree (`consensus`). Confidence that every manual diagram is silent: `official` for what the manual says, which is not the same as a measurement that the bit stays clear.

`U-0001` stays open for three leftovers, not for the steady-state rule: the manual's silence, the unreconfirmed MAME side, and mid-line timing. ares copies the register into the latch immediately when the display turns off, and delays the off-to-on copy until the FIFO is empty (the author marks that delay as precautionary). Genesis Plus GX uses the register bit on the status read with no latch. The test ROM is the `U-0001` procedure (display disabled from reset, poll status in a tight loop, timestamp against HV, save RAM, at least one MD1 and one MD2) plus a mid-line toggle of register `$01` bit 6 in both directions, sampling status against HV on the same line. Until that ROM is run, still implement the OR. Do not implement "vertical blank alone".

### Rendering

Mode 5 draws two scrolling planes, a window that replaces plane A in a rectangle, a sprite layer, and a backdrop. The DAC sees one colour index per pixel, then applies shadow/highlight, then blanking.

#### Planes and the window

A nametable entry is one word:

```
bit 15     priority
bits 14–13 palette
bit 12     vertical flip
bit 11     horizontal flip
bits 10–0  tile index
```

A tile is 8×8 pixels, 32 bytes, in four rows of 4 bytes. In Mode 5 each byte is two pixels, high nibble on the left. The colour is the 4-bit nibble. Palette and priority come from the nametable word, not from the tile. Vertical flip exchanges rows; horizontal flip exchanges pixels inside the row. In interlace mode 2 a cell is 8×16 pixels and the tile index addresses that taller cell; the line inside the cell uses the extra vertical bit.

Horizontal scroll is a pair of 10-bit words per selected line: plane A, then plane B, at the `$0D` base, two words apart. The line index is masked as in register `$0B`. The value is the number of pixels the plane is shifted; the low 4 bits select the pixel inside the first tile, and the rest select the column. The leftmost partial column is why the schedule fetches a column at index −1.

Vertical scroll is 10 bits in VSRAM, plane A in even words and plane B in odd words, read as a pair. Whole-plane mode uses words 0 and 1 for the entire frame. Per-column mode uses pair `n` for the 16-pixel column `n` (up to 16 pairs in H32, 20 in H40). The column-−1 partial cell does **not** use pair `n` for a later column.

H40, the partial column. BlastEm splits by board. On MD2 VA4 and later (its VSRAM population larger than the minimum) the partial column uses VSRAM pair 0, the same value as column 0. On earlier boards the comment says the value varies by console: a stable AND of the two latched words, always zero, or an unstable AND, and the code implements the AND for now. ares always ANDs the last two words of the 40-word VSRAM (words 38 and 39) and cites Wing of Wor / Gynoug. That unconditional AND is the wrong default for a late board. Implement the late-board rule: the partial column uses column 0's VSRAM pair. The early-board AND / zero / unstable-AND split is `unknown` and per die (`U-0003` / `U-0012`, and [new unknowns](#new-unknowns-to-file)). Exodus's fork of this AND differs from `08f388f` by a comment and by spacing around a constant; the operation is the same, so the fork is not a behaviour change.

H32. ares uses 0. BlastEm uses 0 and comments that this is supposed to be true and that the H40 tests were not repeated in H32. `single-source` until that H32 test. Implement 0.

VSRAM population is 40 words (80 bytes) on the boards the manual describes: 20 columns × 2 planes in H40. Whether any revision has a different population is `U-0012`. A read of an unpopulated word returns whatever that RAM does; do not define it as zero. `unknown`, same entry.

The window uses the same pixel format and its own nametable, selected per two-cell column by the test under [`$11`/`$12`](#12--window-y).

**Window nametable layout.** A window row is 64 entries (128 bytes) in H40 and 32 entries (64 bytes) in H32, whatever `$10` says. There are 32 rows. The entry for cell column `x` (0–39 or 0–31) and cell row `y` is at `base + 2·(y·64 + x)` (H40) or `base + 2·(y·32 + x)` (H32), with `y` = internal V bits 7–3. In interlace mode 2 that row index still comes from the counter, so a window row is one 8 × 16 cell. The window is never scrolled. Neither `$0D`/`$0B` horizontal scroll nor VSRAM moves it, and it starts at cell 0 at display X = 0. Plane B is unaffected and keeps scrolling under it. Confidence: `hw-measured` by die analysis (Nuked-MD gate equations for the address; simulated pixel output with a row-coded window nametable: row 1 column 0 showed entry 64 in H40 and entry 32 in H32, and a plane-A fine scroll of 3 did not move the window). `consensus` with BlastEm (64/32-word line offset, no scroll term), ares (`hmask` 63/31, `hscroll` and `vscroll` 0) and Genesis Plus GX (`ntwb | (line >> 3) << (6 + H40)`).

**Window edge with a left window and fine-scrolled plane A.** When the window is on the left (RIGT = 0, 0 < WHP < width) and plane A's fine horizontal scroll `f = hscroll mod 16` is not 0, the first `f` pixels after the window boundary are not plane A's true pixels. They repeat the same `f` pixel positions of the **next** two-cell column, the first full plane-A column after the window. If the boundary is display X `B = 16·WHP`, the plane pixel that should appear at X = `B + i` (for `0 ≤ i < f`) is plane pixel `B + i − hscroll`; the hardware shows plane pixel `B + i − hscroll + 16`. From X = `B + f` onward plane A is correct. A right-side window (RIGT = 1) has no such artefact: plane A is correct up to the boundary and is cut there. Confidence: `hw-measured` by die analysis (Nuked-MD sim: WHP = 5, plane-A scroll 3, a plane pattern that encodes the plane X in each pixel; X = 80–82 showed plane pixels 93–95 instead of 77–79, and X = 83 onward was correct; same in H32). `consensus` with ares (`Layer`: "repeats next column" when the previous column was windowed and fine scroll is non-zero) and Genesis Plus GX ("window bug": the partial column takes `nt[index]` instead of `nt[index − 1]` when plane A starts after the window). The earlier text called this the "first window cell" and rated it `single-source`; both were wrong.

Plane priority at a pixel, after transparency (nibble 0 is absent):

1. Sprite, priority 1, nibble ≠ 0
2. Plane A or window, priority 1, nibble ≠ 0
3. Plane B, priority 1, nibble ≠ 0
4. Sprite, priority 0, nibble ≠ 0
5. Plane A or window, priority 0, nibble ≠ 0
6. Plane B, priority 0, nibble ≠ 0
7. Backdrop

A plane cell's priority bit is remembered for a transparent pixel as well. Shadow/highlight reads that bit. The pixel is still transparent for the list above.

#### Sprites

80 sprites in H40, 64 in H32. Each is 8 bytes (4 words) at the `$05` base:

| word | bits |
|---|---|
| 0 | bits 9–0: Y. In interlace mode 2, Y is 10 bits. |
| 1 | bits 11–10: width in tiles minus 1 (0–3 → 1–4). bits 9–8: height in tiles minus 1. bits 6–0: link. |
| 2 | same packing as a nametable word (priority, palette, flips, tile). |
| 3 | bits 8–0: X. |

Y and X are stored with a bias of 128: a sprite with Y = 128 starts on the first active line, a sprite with X = 128 starts on the first active pixel. Interlace mode 2 doubles the height in pixels (each tile row is 16 pixels) and uses the extra Y bit.

**Interlace mode 2 Y.** Y is compared as a 10-bit number against the doubled line, and the bias is 256: the sprite's first row is doubled line `Y − 256`. Doubled line `d` is shown on field line `d >> 1` of the field whose odd flag equals `d & 1`. A sprite with Y = 256 starts on doubled line 0, one with Y = 257 starts on doubled line 1, and a sprite with Y = 128 is 128 doubled lines above the top of the screen, not on line 0. Cells are 8 × 16, so a tile index addresses 64 bytes and a sprite of height `h` covers `16·h` doubled lines. Confidence: `hw-measured` by die analysis (Nuked-MD sim, interlace mode 2, both fields decoded: Y = 296 drew on field line 20 in both fields, Y = 257 drew on lines 0–7 of one field and 1–8 of the other, Y = 128 did not appear). `consensus` with Genesis Plus GX (`parse_satb_m5_im2` compares 10-bit Y against `((line + 0x81) << 1) + odd`) and ares (`Sprite`, `y = (129 + vcounter) << 1 | field` against `y & 1023`).

**Tile order inside a sprite.** Tiles are column-major. The tile at column `x` (0 … width−1, left to right) and row `y` (0 … height−1, top to bottom) of an unflipped sprite is `tile + x·height + y`. Horizontal flip mirrors the whole sprite: column `x` on screen shows stored column `width−1−x`, and each tile's pixels are mirrored. Vertical flip mirrors the whole sprite: row `y` on screen shows stored row `height−1−y`, and each tile's rows are mirrored. Both flips do both. An unflipped sprite's tiles are fetched left to right; the fetch order under horizontal flip was not traced, only the picture. Confidence: `hw-measured` by die analysis (Nuked-MD sim: a 4 × 3 sprite with a different colour per tile and corner markers per tile, drawn unflipped, H, V and HV; and the VRAM-bus trace, where a 4 × 4 sprite on its row 16 fetched tiles +2, +6, +10, +14). The column-major rule matches every core and the manual's sprite diagram (`consensus`). The flip rows Tiido reported for a Y changed after phase 1 (see phase 2) are a different case and stay `single-source`.

The link is an index of the next sprite to test. Link 0 ends the scan. A link at or past the population (64 or 80) ends the scan. The hardware walks at most 64 (H32) or 80 (H40) links per line, so a cycle in the list does not hang the VDP; it can select the same sprite more than once, which does not change the picture unless the debug register is involved.

Four phases, Kabuto (`hw-measured`):

1. **Two lines before the line is shown.** Walk the linked list using the cached Y and size. Keep the first 20 (H40) or 16 (H32) sprites whose Y range covers the line. The rate is two sprites per slot, which is one sprite per pixel: Kabuto's "VDP cycle" in this paragraph is the two-pixel cycle, not a pixel and not a 68000 clock. The previous draft swapped that rate with the window length (two sprites per pixel for 40 pixels). The window is 40 slots on H40, which tests 80 sprites, the walk limit. It starts 6 slots after the first sprite-pattern fetch of the `s×23` burst and does not scan the external slot between `s×23` and `s×11`. A sprite-table write in that slot does not affect the first 34 sprites and does affect the 46 after them, which is 17 scan slots (34 sprites) already done when the hole arrives. The other 12 slots of the 40 are after that burst. ares also checks two sprites per call and calls it 40 times on an H40 line with the display on, but it starts on the fifth sprite-pattern slot (4 slots after the first fetch, not 6) and has scanned 38 sprites by the hole. **Divergence** on the start and on the 34-versus-38 split. Implement Kabuto's 6-slot start and the 34/46 split. The sprite ROM's rewrite-during-that-slot result is the test. H32 walks at most 64 sprites, so 32 slots at the same rate; Kabuto puts the 64 in parentheses next to the 80 and states the 40-cycle figure for the H40 walk. ares calls the scan 32 times on an H32 line with the display on. No sprites are checked while the display is disabled (Kabuto, and ares returns immediately). The result is a 20-deep (or 16-deep) shift register of sprite indices. The cache is write-through: a VRAM write whose address matches the sprite table updates the cached Y or size/link word. Moving register `$05` does not rebuild the cache. The cache compare includes A16 even in 64 KiB mode. A byte write at an odd VRAM address in 64 KiB mode is a separate question from address bit 0 in 128 KiB mode, and Kabuto left the cache side of it as a TODO. `unknown`. See [128 KiB mode](#128-kib-mode).

2. **One line before.** For each index kept in phase 1, fetch X and the tile word (`S` slots). Unused slots fetch sprite 0 and discard it. Y and size are read from the cache again. The row inside the sprite is `(line − Y) mod 32`, added to the tile address. If software changes Y after phase 1, the sprite is still drawn, using that 5-bit row, so a sprite looks 32 pixels tall and repeating. Vertical flip, per Tiido via Kabuto: height 1 shows rows 0,1,2,3 each flipped; height 2 shows 1,0,3,2; height 3 shows 2,1,0,3; height 4 shows 3,2,1,0. Kabuto did not re-test height 1. `single-source` for the flip order.

3. **The 40 (H40) or 32 (H32) `s` slots that end just before the line is shown.** Phase 3 for display line `L` uses slots 175–197 and 199–209 (H40), or the 26 `s` slots of 143–169 (H32, every slot except E14), of the table row of line `L − 1`. That is the burst after E16 (E13 in H32). It then uses slots 1, 2, 3, 4, 6 and 10 of the row of line `L`. That makes 23 + 11 + 6 = 40, or 26 + 6 = 32. In time it starts at display X ≈ 303 (H40) or 239 (H32) of line `L − 1`, which is during the last 17 active pixels of that line, not in blanking. It crosses the V-counter increment, runs through the right border, horizontal blank and sync, and ends at slot 10, display X ≈ −27 of line `L`, in the left blanking. The old wording, "horizontal blank of the line being shown", meant this window loosely. Confidence: `hw-measured` by die analysis (Nuked-MD sim: tile addresses fetched in the burst and in slots 1–10 belong to the same sprite row, the row of line `L`). The slot positions are Kabuto's table (`hw-measured`), with the H32 mid-burst slot as in [U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md). For each phase-2 slot, fetch `width` tile rows (`s` slots) and composite them into a 320-pixel (H40) or 256-pixel (H32) line buffer. The buffer cell is 7 bits: 4 colour, 2 palette, 1 priority. Nibble 0 does not overwrite an earlier sprite. Later sprites lose to earlier ones regardless of priority. The buffer was cleared to 0 during phase 4 of the previous line. Slots past the last real sprite still fetch, and the data is discarded. Fetching past slot 20 reads addresses that are not a real cache entry; Kabuto saw slots 32–39 alias onto slots 0–7 because the index is 5 bits.

4. **The line itself.** The line buffer is a third plane in the priority list. It is shifted out 8 pixels at a time. The cell is cleared as it is displayed (Kabuto's best fit: clear on the 7th pixel of each group of 8). The buffer is not read and not cleared during vertical blank or while the display is disabled.

**Sprite mask.** (H32: see the note at the end of this paragraph.) If a phase-3 slot has X = 0 and the previous slot that was read had X ≠ 0, no further sprite pixels are composited on this line. Fetches still happen. The mask clears at the start of the next line. A line whose first sprites have X = 0 is masked only when the previous line used every pattern slot and the last of those belonged to a sprite with X ≠ 0. Unused slots at the end of a short line behave as X = 0, so a real sprite with X ≠ 0 followed by the padding masks the rest. Kabuto did not test H32. The die model applies the same rule in H32 (Nuked-MD sim, H32 and H40 side by side: an X = 0 sprite after an X ≠ 0 sprite hid the next sprite on its lines; an X = 0 sprite first on a line hid nothing; X = 1 is an ordinary off-screen sprite). H32 masking is therefore `hw-measured` by die analysis and `consensus` with ares. The Nemesis sprite-masking ROM on a console is the confirmation ([U-0110](../../unknowns/U-0110-md-vdp-h32-sprite-mask.md)).

**Caps.** Phase 1 keeps at most 16 (H32) or 20 (H40) sprites. Phase 3 fetches at most 32 or 40 tile rows (256 or 320 pixels). The count cap sets SOVR. Whether the pixel cap also sets it is `unknown`; see [Status register](#status-register). Sprites with an index ≥ 80 have no cache row: phase 1 reuses the previous sprite's Y/size/link with bits falling to 0, and can enqueue an index ≥ 80. Kabuto could not make the resulting picture repeatable. `unknown` past "indices ≥ 80 are not ordinary sprites".

In H32 the cached Y/size/link of sprites 64–79 is left over from the last H40 frame. Phase 1 will still follow a link into that range. Phase 2 then fetches X and the pattern from sprites 0–15. Kabuto, from Tiido. `single-source`.

The line immediately before the first active line is internal line 511. Phases 1–3 run for it so that line 0's sprites exist. It is not normally visible. The line after the last active line (224 in V28) only gets four pattern fetches before the prefetch for line 511 resets the sprite index. Forcing those pixels on with the debug register shows at most those four, unless the mask rule above preserves them. Kabuto. The die model places those four fetches at slots 175–178 (H40) or 143–146 (H32) of the last active row, and the line-511 burst from slot 179 (147) of the `0x1FE` row; see [Slot schedule](#slot-schedule), *Where the schedule switches*. By Kabuto's phase-1 placement (six slots after the burst starts, slot 181 in H40), line 0's phase 1 runs after the switch to the active column. Phase 1 reads the sprite cache, not VRAM, so the bus trace cannot show it directly; line 0's sprites are drawn, so it ran. Line 0's phase 2 and phase 3 run on the `0x1FF` row.

#### Shadow and highlight

When register `$0C` bit 3 is set, the colour index from the priority list is drawn in one of three analog gains: shadow, normal, highlight. The CRAM word is not modified. The gain is chosen as follows (Kabuto, and the same decisions are in ares's pixel function):

- Start from the planes. If either plane cell that covers this pixel has priority 1, start at normal. If both have priority 0, start at shadow. This uses the cell's priority bit even when that plane's nibble is 0.
- If the winning pixel is a sprite:
  - Colour index `0x3F` (palette 3, colour 15): do not draw the sprite; force shadow on whatever is behind.
  - Colour index `0x3E` (palette 3, colour 14): do not draw the sprite; if the pixel was normal, make it highlight; if it was shadow, make it normal.
  - Colour index `0x0E`, `0x1E` or `0x2E`: draw the sprite, and force normal. The test Kabuto deduced is "low nibble = 14", without checking the palette. That is why palettes 0–2 colour 14 also suppress shadow.
  - Any other sprite colour: draw it. If the sprite cell has priority 1, force at least normal (a high-priority sprite is not shadowed). If it has priority 0, keep the plane-derived gain, so a low-priority sprite is shadowed exactly when both planes are low priority.

Shadow and highlight do not apply a separate analog amplifier or a digital `>> 1` shift. They select lower or upper taps on the same 17-tap on-die RGB DAC ladder that produces normal and Mode 4 colours; see [Video DAC output levels](#video-dac-output-levels). Do not ship a `>> 1` shift and call it measured.

#### Video DAC output levels

Each of the three RGB channels has an on-die tapped-resistor DAC. `TmEE` describes it from die shots as a resistive strip between the analog supply and analog ground, tapped along its length, each tap switched by one of 17 transistors under 17 logic signals; `Plutiedev-ramp` describes the taps as evenly spaced. `SEGAChips-DAC` publishes two unannotated micrographs titled "RGB DAC" that show three identical blocks beside five bond pads. That page has no text, so reading the pads as AVDD, R, G, B and AVSS is ours, not the source's. The ladder exposes **17 discrete voltage taps** per channel: 15 ordered taps for Mode 5 (`L[0]` through `L[14]`, covering normal, shadow and highlight) plus 2 dedicated intermediate taps for Mode 4 (Master System compatibility). In a stock console the response is non-linear — steeper at the dark and bright ends and compressed through the middle — rather than a uniform linear step (`TmEE`, `Plutiedev-ramp`, `SpritesMind-4.7V`).

The curve is a property of the VDP under the board's load, not of the ladder alone. In 2022 `TmEE` and Eke reported that the unloaded VDP output is roughly linear, and that the compression comes from the DAC's high output impedance driving the board's voltage dividers, which all measured models share (`TmEE`, SpritesMind `t=2189`, posts `p37497`–`p37498`). The table below is the stock-load output. A board with a different load (another divider or encoder, an RGB amplifier mod) can bend it differently; that is open in [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md).

**Mode 5 tap indexing.** For a 3-bit CRAM component `c ∈ 0..=7` (CRAM bus nibble `2c`: `0, 2, 4, 6, 8, A, C, E`), the DAC selects one of the 15 Mode 5 taps `L[0..=14]`:

- **Normal:** `L[2c]` (even taps: `0, 2, 4, 6, 8, 10, 12, 14`).
- **Shadow:** `L[c]` (lower eight taps: `0..=7`).
- **Highlight:** `L[c + 7]` (upper eight taps: `7..=14`).

Consequences of the shared ladder: shadow `c = 7` and highlight `c = 0` drive the exact same tap (`L[7]`, ~50.8 % of peak); shadow on even `c = 2k` (`0, 2, 4, 6`) drives the same tap as normal `k` (`0, 1, 2, 3`); highlight on odd `c = 2k − 7` (`1, 3, 5, 7`) drives the same tap as normal `k` (`4, 5, 6, 7`); and highlight `c = 7` drives `L[14]`, identical to normal `c = 7` (peak white does not exceed normal white).

**Complete 17-tap measurement (`TmEE`).** Measured by Tiido Priimägi (`TmEE`) in 2015 with test ROMs that show the 8 normal, 8 shadow and 8 highlight levels. The readings are in millivolts at the board RGB voltage-divider output before the video encoder, relative to the lowest output level rather than ground, taken at the centre of a noisy trace. His earlier readings at the VDP pins differed from these by ±1 8-bit level. He found the same levels on MD1, several MD2 ASICs and the ASIC shared by MD2 and Genesis 3, and on all three channels (`TmEE`, SpritesMind `t=2188` posts `p27350` and `p27361`; Mode 4 levels from `t=2189` post `p27367`). The 17 taps are consolidated in NESdev `t=18403#p233530` (2019). Identical 8-bit values, without attribution, are on `Plutiedev-ramp`:

| DAC tap | Mode 5 index | measured (mV) | reported ratio | `mV / 951` | published 8-bit | modes using tap |
|---:|---:|---:|---:|---:|---:|---|
| 0 | 0 | 0 | 0.000 | 0.0000 | 0 | Normal `0`, Shadow `0`, Mode 4 `0` |
| 1 | 1 | 108 | 0.113 | 0.1136 | 29 | Shadow `1` |
| 2 | 2 | 192 | 0.202 | 0.2019 | 52 | Normal `1`, Shadow `2` |
| 3 | 3 | 261 | 0.274 | 0.2744 | 70 | Shadow `3` |
| 4 | 4 | 324 | 0.341 | 0.3407 | 87 | Normal `2`, Shadow `4` |
| 5 | — | 368 | 0.387 | 0.3870 | 99 | Mode 4 `1` |
| 6 | 5 | 378 | 0.397 | 0.3975 | 101 | Shadow `5` |
| 7 | 6 | 432 | 0.454 | 0.4543 | 116 | Normal `3`, Shadow `6` |
| 8 | 7 | 483 | 0.508 | 0.5079 | 130 | Shadow `7`, Highlight `0` |
| 9 | 8 | 537 | 0.565 | 0.5647 | 144 | Normal `4`, Highlight `1` |
| 10 | 9 | 588 | 0.618 | 0.6183 | 158 | Highlight `2` |
| 11 | — | 604 | 0.634 | 0.6351 | 162 | Mode 4 `2` |
| 12 | 10 | 642 | 0.675 | 0.6751 | 172 | Normal `5`, Highlight `3` |
| 13 | 11 | 699 | 0.735 | 0.7350 | 187 | Highlight `4` |
| 14 | 12 | 768 | 0.807 | 0.8076 | 206 | Normal `6`, Highlight `5` |
| 15 | 13 | 849 | 0.893 | 0.8927 | 228 | Highlight `6` |
| 16 | 14 | 951 | 1.000 | 1.0000 | 255 | Normal `7`, Highlight `7`, Mode 4 `3` |

Arithmetic note on `TmEE`'s table: at Mode 5 index 2 (`192 mV`), `192 / 951 = 0.20189…`, which `TmEE` printed rounded to `0.202` and scaled to `round(0.202 × 255) = 52` (also the value published by `Plutiedev-ramp`), whereas direct `round(192 × 255 / 951) = 51`. At Mode 4 tap 11 (`604 mV`), `TmEE`'s SMS-mode measurement (`t=2189`) had a `952 mV` peak (`604 / 952 = 0.6345 → 0.634`), and both ratios round to `162`. All other 15 entries match `round(mV × 255 / 951)` identically. The ratio column is not a uniform rounding of `mV / 951` either: taps 1 and 14 print `0.113` and `0.807` against `0.1136` and `0.8076`, which does not change their 8-bit values.

**Tap 2 carries 52, not 51.** The profile uses the published 8-bit column, which is `round(reported ratio × 255)` at all 17 taps, and does not recompute from millivolts. Reasons: (1) `TmEE` published the 8-bit table first (`p27350`, "derived from hardware measurements") and the millivolt list a day later (`p27361`), so the millivolt list is not shown to be the sole input of the 8-bit table; (2) the 51/52 difference (0.48/255) is below the ±1-level uncertainty the author states for his own readings; (3) 52 is the value every downstream source carries, so a profile that says 51 would look like a disagreement where there is none. An implementer hard-codes the 15 + 2 published values and does not derive them from the millivolt column.

**Mode 5 CRAM lookup and source comparison.** The table below lists `TmEE` / `Plutiedev-ramp` alongside a second, independent 0.0–4.7 V measurement (`SpritesMind-4.7V`: an oscilloscope capture at the VDP's R and G output pins in a working console, which is before the board divider but under its load, read to 0.1 V; scaled here as `round(V / 4.7 × 255)`). Do **not** average the two tables:

| CRAM nibble | `c` | Normal (`TmEE`, mV / 8-bit) | Shadow (`TmEE`, mV / 8-bit) | Highlight (`TmEE`, mV / 8-bit) | `SpritesMind-4.7V` (N / S / H, 8-bit) |
|---|---:|---|---|---|---|
| `0` | 0 | 0 mV / **0** | 0 mV / **0** | 483 mV / **130** | 0 / 0 / 130 (0.0 / 0.0 / 2.4 V) |
| `2` | 1 | 192 mV / **52** | 108 mV / **29** | 537 mV / **144** | 49 / 27 / 146 (0.9 / 0.5 / 2.7 V) |
| `4` | 2 | 324 mV / **87** | 192 mV / **52** | 588 mV / **158** | 87 / 49 / 157 (1.6 / 0.9 / 2.9 V) |
| `6` | 3 | 432 mV / **116** | 261 mV / **70** | 642 mV / **172** | 119 / 71 / 174 (2.2 / 1.3 / 3.2 V) |
| `8` | 4 | 537 mV / **144** | 324 mV / **87** | 699 mV / **187** | 146 / 87 / 190 (2.7 / 1.6 / 3.5 V) |
| `A` | 5 | 642 mV / **172** | 378 mV / **101** | 768 mV / **206** | 174 / 103 / 206 (3.2 / 1.9 / 3.8 V) |
| `C` | 6 | 768 mV / **206** | 432 mV / **116** | 849 mV / **228** | 206 / 119 / 228 (3.8 / 2.2 / 4.2 V) |
| `E` | 7 | 951 mV / **255** | 483 mV / **130** | 951 mV / **255** | 255 / 130 / 255 (4.7 / 2.4 / 4.7 V) |

Every entry of `SpritesMind-4.7V` is within −3 to +3 of `TmEE` on the 0–255 scale. Scaling `TmEE`'s ratios to 4.7 V and rounding to 0.1 V reproduces 14 of the 15 readings. The exception is Mode 5 index 6 (normal 3, shadow 6): the scaled value is 2.134 V, but the reading is 2.2 V, 0.066 V higher and just outside half a reading step (+3/255). The two measurements are independent: different people and instruments, five years apart, and different probe points (VDP pin against divider output, which `TmEE` found to differ by ±1 level). They agree on the 15-level shared-ladder topology and the curve shape, to within about ±3/255. That makes `SpritesMind-4.7V` a coarse cross-check of `TmEE`: it confirms the shape, but not the individual values below its resolution. It covers R and G only. Both sources were directly retrieved on 2026-12-04.

**Projection policy (DAC voltage to displayed RGB).** This is a project presentation decision, not a hardware claim. The 8-bit values above map the black-referenced level `V / V_max` linearly onto 8-bit sRGB code values, using the published column (`round(reported ratio × 255)`; see *Tap 2 carries 52* above). The VDP's analog RGB output is treated as a gamma-encoded video signal, the same as sRGB code values, which is `top-gfx`'s composition space (frontend plan Q27). Black is level 0 and peak white is 255. No black-level offset or encoder gain is modelled. No extra display gamma or CRT phosphor transform is baked into the DAC table; monitor transfer curves belong to shaders and final presentation (ADR-0005 §3.2, §8.1).

**Confidence and die/revision scope.**

- **TmEE 17-tap table and shared-ladder S/H indexing:** `hw-measured` (`TmEE`). The shape and topology are cross-checked by an independent coarse measurement (`SpritesMind-4.7V`, 0.1 V). The individual values are not cross-checked below about ±3/255, and blue is covered only by `TmEE`'s statement that all channels match. `Plutiedev-ramp` states the indexing (normal every other value, shadow the first eight, highlight the last eight) which agrees with the `NSHs` column of `TmEE`'s 2019 table. `SEGAChips-DAC` shows three identical DAC blocks and no more.
- **Die/revision scope and per-component caveat:** `TmEE` reported identical curves across the MD1 (315-5313 / YM7101) and MD2 ASIC boards he measured and across R, G and B, but published one combined table without per-VA, per-die, instrument or termination-load records. `Plutiedev-ramp` carries an explicit warning under Mode 4 stating that *"ramps can be slightly different per component, and again this differs per VDP revision, so consider this information outdated"* without publishing replacement numbers. Per-die and per-board variations across YM7101 rev C/D/E, FC1001, FC1004, FF1004, Toshiba T9N13BF / TC6158AF, FJ3002 and FQ8007 (plus board voltage dividers and video encoders CXA1145 / CXA1645 / MB3514 / KA2195D) are therefore unsettled and belong to [U-0004](../../unknowns/U-0004-md-integrated-asic-revision-differences.md), while bench cross-checking and per-channel verification remain open in [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md) (and 32X mux relative levels in [U-0334](../../unknowns/U-0334-x32-mux-colour-levels.md)).

#### Blanking, the left column, and CRAM dots

Blanking is applied after the palette lookup. A CRAM dot that falls in a blanked pixel is not visible. Kabuto.

Register `$00` bit 5 replaces the leftmost 8 active pixels with the backdrop, after the planes have been drawn.

A CRAM write uses the CRAM for the CPU at the same time the DAC wants it for the pixel at that slot. The pixel shows the write data, or a corrupted mix, for one pixel, and for a second pixel when another CRAM write is already the next FIFO entry (the dot stretches). ares draws the dot at internal-H×2+1 and, if the FIFO still has a CRAM write or a refresh collides, holds it for the next pixel. Kabuto places the first *visible* dot opportunity at display X = −3, which is external slot E1. Dots on E0 and on E17 are in blanking and are invisible. The 15 mid-tile slots and the two end-of-line slots are the ones captures show. Implement the dot on the external slot that performs the CRAM write, at the X in the anchor table. In internal-H terms the dot leaves the DAC two pixels after the slot starts (slot at `h`, dot at `h + 2`), in both modes, with X = 0 at `0x01A`. Confidence of the X coordinates: the anchor is `hw-measured`, the other X values are derived from it.

Mid-line register writes take effect at the next slot that reads that register, not at the next line, except where a latch is documented:

- The horizontal mode (register `$0C` bits 7 and 0) is sampled per pixel for the clock, and sampling it mid-line is the hazardous case in [Slot schedule](#slot-schedule).
- Display enable is sampled per slot for "is this slot external?".
- The window registers `$11` and `$12` are latched once per line at internal H `0x148` (H40) or `0x108` (H32). A mid-line write applies from the next line. The earlier text said "sampled per cell"; the die model and three cores latch per line.
- Horizontal-scroll mode and the scroll base are read at the `H` slot.
- Backdrop is read per pixel.

There is no general "registers latch at horizontal blank" rule. The manual's diagram that suggests the horizontal interrupt is the moment settings change is the software convention, not a hardware latch.

#### Display disabled

Register `$01` bit 6 clear:

- The border-force stage is on, so the DAC outputs the backdrop. It turns on and off a few pixels early, and the pixels fetched on the bus at that moment leak through as garbage. Kabuto.
- Sprite pixels are forced off as well.
- The slot table's inactive column applies, including the extra refresh at slot 6 (see the confidence note there). Deep vertical blank uses that same column while the display is still enabled. Turning the display off is not required for a full-line DMA during deep blank.
- Phase 1 does not scan, and phase 3 does not composite. Missing an `S` slot (because the display was off when that slot arrived) masks later sprites on that line. Missing an `s` slot delays the sprite fetch and reduces how many tiles fit. Missing the `H` slot reuses the previous line's scroll. Kabuto. He also notes that the number of access slots lost to a disabled display is not exactly the same for phase 1 and phase 3, which is his own reason not to treat "every non-refresh cycle is an access slot" as slot-accurate for the scan.

Disabling the display only in the border is the case that preserves the active picture, at the cost of sprite slots. Disabling it mid-picture breaks both planes and sprites.

### 128 KiB mode

Register `$01` bit 7 selects a different DRAM address scramble, intended for two 64 KiB chips. A retail Mega Drive has one 64 KiB chip, except the Teradrive, which has 128 KiB (SEGAChips revision table). With one chip:

- A word write stores only the low byte. The high byte goes to the missing chip.
- A word read returns the low byte in both lanes.
- Address bit 0 of a CPU/DMA word write is ignored. That is the address-pin behaviour. It is not the same question as a byte write at an odd address in 64 KiB mode, which is the sprite-cache TODO in phase 1.
- Address bit 16 is decoded for nametables, scroll, sprites and the DMA destination. For the horizontal scroll table, ares takes that bit from `$0D` bit 6. BlastEm and Genesis Plus GX mask `$0D` to six bits, so in those cores scroll A16 stays 0. `single-source` for bit 6 as the source of scroll A16. The other base registers already name their own high bit as A16 in the register map.
- Throughput of VRAM writes matches CRAM (one slot per word).

Kabuto's remap, from a 128 KiB-mode write address `a` to the 64 KiB byte that actually changes on a Model 1:

```
(((a & 2) >> 1) XOR 1) | ((a & 0x400) >> 9) | (a & 0x3FC) | ((a & 0x1F800) >> 1)
```

Increment by 4 walks every fourth byte, and each 1 KiB page must be written separately because bit 10 of `a` flips bit 1 of the stored address. Genesis 3 does not use this scramble: the same trick works with target address `a XOR 1`, increments that are multiples of 2, and no 1 KiB page break. Kabuto, `hw-measured` on both.

The address-pin scramble for the three maps (64 KiB Mode 5, 128 KiB Mode 5, SMS), as Kabuto traced it, is the table in his "Address mapping" section. Mode 5 fetches are always 32 bits. SMS mode forces address bits 14 and 15 to 0 and still reads 32 bits, discarding the high 16, which come from the address plus 512 and do not wrap at 16 KiB.

### Mode 4

Mode 4 is the SMS-compatible picture mode. It is selected when register `$01` bit 2 is clear and register `$00` bit 2 is set. The rest of the console stays a Mega Drive: the CPU is a 68000, the port is 16-bit, and the Z80 is still the Z80. The native 68000 interface expects word accesses. For Z80 byte ports with /M3 asserted, see the `PBC bus contract` (`crates/top-core/src/md/pbc.rs`). DMA-specific registers cannot be written (register number > `$0A` is ignored). Kabuto did not test whether a DMA that was armed before the switch still runs. `unknown`.

What Mode 4 changes, at the level this spec requires:

- One real plane (plane A), SMS tile format (4 bitplanes, one bit of eight pixels per byte, 32 bytes per tile still).
- 16 KiB of the VRAM is addressed. Bits 14 and 15 are forced 0.
- Sprite and background limits are the SMS ones during the Mode 4 schedule, not the Mode 5 20/40 caps. Kabuto's reconstructed slot string is incomplete (he marks runs as unknown). `U-0002`.
- CRAM in Mode 4 uses a 6-bit SMS packing. Writing a Mode 5 colour while Mode 4 is selected stores it with the bit layout Kabuto gives: Mode 5 `--bbb-ggg-rrr-` against Mode 4 `--------bbg-grr-`.
- A debug-register force can show a fake plane B, which is the extra 16 bits the 32-bit DRAM read returned (the word 512 bytes later in the Mode 4 map) decoded as Mode 5 pixels, 8 pixels later than plane A. A fake H40 in Mode 4 keeps the H32 slot timing, displays 320 pixels, and paints bus garbage in the extra 8 cells, with sprites 0–3 composited at the wrong X. Both are Kabuto, `hw-measured`, and neither is needed to boot a Mode 5 game. Implement them only behind the debug register and a Mode 4 switch; the slot string must not be invented past his sketch.

His sketch, explicitly incomplete:

```
| S4 S5 s4 s4 s5 s5 S6 S7 s6 s6 s7 s7 |  (refresh/external, unknown length)
| Y Y Y Y Y Y Y Y |
| (A r a a  A Y a a  A Y a a  A Y a a) × 8 |
| r r r r |
| S0 S1 s0 s0 s1 s1 S2 S3 s2 s2 s3 s3 |  (refresh/external, unknown length)
```

`Y` is a sprite-Y fetch (two Y entries per fetch, 32 of them implied). This is a reconstruction from the TMS9918 timing and from border garbage, not a logic-analyser capture. Confidence `single-source`.

**Native 68000 session.** R0.M4 and R1.M5 select the picture independently of the motherboard bus mode. Setting R1.M5 again selects Mode 5 with its retained registers. The MD word-port contract and register retention are described in [Registers](#registers) and Kabuto's [hardware notes, Mode 4](https://plutiedev.com/mirror/kabuto-hardware-notes) (`hw-measured` for retention, `single-source` for native mode selection and colour packing). The `Genesis Mode 4 VRAM capture` (`crates/top-vdp/src/ports/pbc.rs`) supplies relative active-line slot positions (`hw-measured` on the captured configuration). Neither source establishes the native CPU strobe phase at a mid-line switch.

[HACK-0013](../../hacks/HACK-0013-native-md-mode4-timing.md) applies the PBC fetch rotation and 192-line progressive H32 picture to this native selection. It keeps native word transfers, status reads and interrupt delivery. Native output interprets the retained CRAM word in Mode 4 packing and selects the measured four-level [DAC](#video-dac-output-levels). The colour observed immediately after a native switch without a CRAM rewrite, fetch-latch contents at entry and exit, service of outstanding transfers, and the approximation of retained H40 with 256 pixels are `unknown` or incomplete. [U-0002](../../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md) records the measurement needed.

### Debug register

The following bit table is **debug register 0**, written through `$C0001C`.
`Debug-doc` describes register selection through `$C00018` bits 11–8 and
registers 0–7 writable, 15 readable (`single-source`). Selector-15 readback
is a documentation lead, not an adopted read contract; it remains U-0003
and is not established or ruled out by the residue observations above.
This amendment covers only selector 0; do not apply this table to another
selector. Selector reset/readback and the other debug registers remain U-0003.

Not latched cleanly: the VDP samples the data bus early and briefly sees
whatever was left there, so even rewriting the same value can glitch.
Kabuto's MD1 observations establish the hazard (`hw-measured` for that
hardware class); exact transient values/timing and other revisions remain
`unknown`. The deterministic steady-state approximation continues to use
[HACK-0009](../../hacks/HACK-0009-md1-debug-layer-forcing.md).

| bits | effect on the boards he measured |
|---|---|
| 0 | None he could use. |
| 1 | No immediate picture effect. Overdrive 1 fails to boot; a Mega EverDrive enters a CRAM DMA loop at startup. |
| 2 | None he could use. |
| 3 | DMA crashes. A debug build hung after about four word writes to VSRAM. Separately reported, by a wiki note he cites, as vertical streaks that look like a stuck 68k→CRAM DMA. |
| 4 | None he could use. |
| 5 | Address scramble collapses. The VDP sees a 256-byte repeating set. He was not confident of the set years later. |
| 6 | Planes forced off, border stage on. Does **not** free the slots the way register `$01` bit 6 does. |
| 8–7 | `00` normal. `01` sprite forced. `10` plane A forced. `11` plane B forced. Combined with bit 6: that plane alone, including the border. Without bit 6: that plane is forced on *in addition* to the normal winner, and the two colours are AND-ed before the palette lookup. |
| 11–9 | PSG debug. Bit 9 replaces the PSG DAC with the volume of the channel selected by bits 11–10 (`00` tone 1, `01` tone 2, `10` tone 3, `11` noise). Found by other authors; Kabuto reports it. |
| 12 | Freezes the phase-2 sprite-attribute buffer. |
| 13 | Freezes the sprite line buffer. |
| 14 | Freezes the phase-1 sprite-index shift register. |
| 15 | None he could use. |

The AND in the "forced plane, bit 6 clear" mode is clean on later ASICs and metastable on many early 315-5313 / YM7101 parts, Hitachi-made ones in particular. Metastability writes garbage back into CRAM (the palette RAM writes on read). Kabuto's survey: about 30% of Model 1 boards, very few Model 2 boards. Per-chip behaviour is `U-0003` and `U-0004`. The bit meanings above are `hw-measured` for the MD1 class he developed on, and `unknown` for every other die.

Bits 12–14 are how Overdrive 2 holds a sprite row or a line-buffer pattern. They are the effects he documented, not a general-purpose API. A game that does not write `$C0001C` must not see them.

##### Debug subset and strict-mode boundary (reference 364)

`Debug-doc`, §§"Bits 8-6", "Bits 11-9", "Bits 14-12", independently
documents the useful subset. The modelled mask is `$7FC0` (bits 6–14).
This is **not** an ignore mask. Preserve all 16 raw bits for diagnostics.
For bit 9 clear, bits 11–10 have no steady-state effect on rendering or
PSG output; the exact four neutral values are `$0000`, `$0400`, `$0800`,
`$0C00` with every other bit clear (`single-source`, `Debug-doc`).
Neutral means the latched setting; it does not assert glitch-free writes.

Bit 9 set is an **audio effect**, not a rendering mode error or a safe
no-op. Bits 11–10 select tone 1, tone 2, tone 3, noise in that order;
the PSG output uses that channel's volume level instead of normal waveform
mixing (`single-source`, `Debug-doc`; Kabuto attributes discovery to other
authors). The 2012 "PSG disabled" result on MD1 VA5 NTSC (`Debug-VA5`)
does not establish that all four selector settings mute. Route this state
to the PSG integration; do not silently drop it just because the renderer
does not consume it. Exact DAC scaling/transitions remain U-0003.

No retrieved source establishes bits 0, 2, 4, or 15 as safe no-ops.
Kabuto's dash means no useful result, not a tested absence of effects;
bits 1, 3 and 5 have known hazards but incomplete mechanisms. The
unresolved mask is therefore `$803F` (`unknown`, U-0003). In strict mode,
stop on any set bit in that mask before the first affected operation,
reporting raw value, selector, writer PC and U-0003. Known bits are not
stops solely because they are debug bits; HACK-0009 may independently stop
an operation whose electrical/border behaviour still needs its hypothesis.

Normal-play policy for unresolved register-0 bits is explicitly
[HACK-0011](../../hacks/HACK-0011-md-vdp-debug-unresolved-bits.md): retain
the raw value, model `$7FC0`, omit `$803F` effects with a visible hypothesis
activation. This is an inaccurate compatibility fallback for some hardware
sequences, **not** evidence that the bits are harmless. It is disabled in
strict mode. Do not apply it to a nonzero debug selector, Mode 4, or a
different revision profile without extending U-0003 and the hack's scope.

##### Debug implementer checklist and vectors

- Separate selector state, raw register-0 state, rendering effects and PSG
  override. Save them deterministically; do not turn selector writes into
  register-0 data writes. Nonzero selectors are outside this subset.
- Permit the inactive PSG selectors without requiring a new hack. Integrate
  active PSG override before claiming bit 9 support; its quantitative audio
  unknown must remain visible and strict must stop if that unknown is needed.
- Keep sprite phase freezes distinct. Setting bit 13 is not a permanent
  "hide sprites" flag; use the phase-qualified behaviour in Kabuto v1.5,
  "Debug register bits", and retain uncertainty for unmodelled phases.
- Neither layer forcing nor sprite freezes create extra VRAM slots
  (`Debug-doc`, general remarks; Kabuto). Keep ordinary display-enable and
  debug display suppression separate.
- HACK-0011 is active. The early-profile register-0 write path requires it
  for every bit in `$803F`, including bits 0/2/4/15. The retained hypothesis
  bitset and session options expose it alongside the other video hypotheses.
- The focused reference 364 replay captured selector 0, word `$3B3B`, Z80 writer
  PC `$3B04` for `ec69c4bfbaf3325d9bbdaac0e5da7d470c31bdb2`.
  It completed 1102 fields in normal mode. This is a software observation.

Vectors assume selector 0, Mode 5, and a steady-state clean digital model.
The layer/freeze rows inherit Kabuto's MD1-class confidence; PSG and neutral
selector rows are `single-source` (`Debug-doc`). Hypothesis rows are
`unknown`. Strict-mode results are in addition to the HACK-0009 boundary
above. Index mixing happens **before** CRAM lookup, not on RGB values.

| Debug word | Normal-play expectation | Strict expectation |
|---|---|---|
| `$0000`, `$0400`, `$0800`, `$0C00` | Normal video and PSG | No mode stop for the latched value |
| `$0040` | Backdrop; ordinary VRAM schedule | Known bit; preserve HACK-0009 boundary |
| `$0080`, `$0100`, `$0180` | Normal winner AND sprite / A / B index | HACK-0009 required for clean-AND approximation |
| `$00C0`, `$0140`, `$01C0` | Sprite / A / B only, including border data | HACK-0009 required where its border hypothesis applies |
| `$1000` | Freeze phase-2 attribute buffer | Known bit; unmodelled phase detail remains U-0003 |
| `$2000` | Freeze sprite line buffer (phase-qualified) | Same qualification |
| `$4000` | Freeze phase-1 sprite-index shift register | Same qualification |
| `$0200`, `$0600`, `$0A00`, `$0E00` | Video unchanged; PSG volume source 1 / 2 / 3 / noise | No renderer mode stop; stop at first override sample until U-0003 audio scaling is specified |
| `$0001`, `$0004`, `$0010`, `$8000` | HACK-0011; no modelled bit effects | Stop U-0003 / HACK-0011 |
| `$0002`, `$0008`, `$0020` | HACK-0011 omits known boot/DMA/address hazards | Stop U-0003 / HACK-0011 |
| `$8040` | HACK-0011 plus backdrop from bit 6 | Stop for unresolved bit 15 before affected operation |

For a clean-AND vector, normal index `$35` and forced A index `$2A`
with `$0100` give `$20`; with `$0140`, A alone gives `$2A`.
For each freeze, seed different entries, activate during its producer and
consumer phases separately, and check which old entry is reused; do not
accept an all-black frame as proof. Exact pixel transients are not goldens
until U-0003 is measured. These vectors do not promise that the reference 364 title
works with the fallback; replay and inspect the captured value after implementation.

### Reset and power-on

No official source states the register values, the FIFO occupancy, the command latch, or the VRAM/CRAM/VSRAM contents at power-on or after a 68000 reset.

What is safe to implement, because it is the only state in which the boot ROM is known to run:

- Display disabled until software sets register `$01` bit 6. This is the observed boot, not a measured reset value of that bit. `single-source`.
- DMA not running, command latch clear, FIFO empty. Same confidence: it is the state every boot ROM assumes, not a capture.
- VRAM, CRAM, VSRAM, the horizontal-scroll line and the sprite cache are **undefined**. They are not zero. `U-0010`. An implementation that needs determinism uses a seeded pattern recorded in the test log, and does not pretend the seed is silicon.

Reading the HV counter and the status register immediately after reset must not hang. The values are whatever the counters do from their own reset, which is not documented. `unknown`.

### Revisions

Chipset per board, from the SEGAChips revision table. Photos exist for some rows (`hw-measured` identity); the behavioural notes are `single-source` unless a second source is named.

| boards | VDP silicon | note |
|---|---|---|
| MD1 VA0–VA3 | YM7101 | Discrete. EDCLK is a separate circuit (VA0 discrete, VA1 315-5339, VA2 315-5345, VA3 inside the arbiter). |
| MD1 VA4–VA6.8 | YM7101 or FC1001 | FC1001 is the YM7101 on a thinner process. VA5 arbiter is 315-5402 (TMSS disputed, `U-0011`). VA6+ arbiter is 315-5433. |
| MD1 VA7, MD2 VA0–VA1.8, VA3, CDX, Wondermega, Nomad (FF1004), Mega Jet, LaserActive, Mega PC | FC1004 or FF1004 | VDP, arbiter, I/O, FM and TMSS in one ASIC. FM is the YM3438 cell. |
| MD2 VA2 / VA2.3 | Toshiba T9N13BF or TC6158AF | Discrete YM2612 beside the ASIC. TC6158AF is reported to have broken shadow/highlight. `single-source`. `U-0004`. |
| MD2 VA4, Genesis 3 VA1 | FJ3002 | 68000 and Z80 integrated. 128 KiB remap is the Genesis 3 formula above. |
| Genesis 3 VA2, Pico, clones | FQ8007 | Same class as FJ3002 for the purposes of this spec. Differences are `U-0004`. |
| Teradrive | YM7101 | Discrete YM3438. 128 KiB of VRAM actually fitted. |

Sega Retro has claimed that the VA7 integrated VDP has broken PAL. The docs census records that claim as unverified and in conflict with other revision notes. `unknown`, `U-0004`, `U-0015`.

Debug-register plane-AND instability is concentrated on early 315-5313 / YM7101, not on the integrated ASICs. `U-0003`.

## Claims, citations and confidence

Citation shorthand used above and in this table:

- `manual` — Genesis Software Manual, Sega, scan transcribed as `archived project notes/references/text/segaretro-mega-drive-official/genesissoftwaremanual.txt`. OCR is poor; bit positions were taken from the diagrams that are still legible and from Plutiedev's register reference, which matches those diagrams.
- `Kabuto` — *SEGA Mega Drive / Genesis hardware notes*, mirror `https://plutiedev.com/mirror/kabuto-hardware-notes`, the text extracted for this spec. Hardware notes from Overdrive 2, 2017-04-19 public text.
- `Plutiedev` — `https://plutiedev.com/vdp-registers` and `https://plutiedev.com/vdp-commands`, both fetched 2026-11-29.
- `Plane-tests` — [SpritesMind, *Titan's Mega Drive tech docs including Debug Register*, page 2](https://gendev.spritesmind.net/forum/viewtopic.php?t=2604&start=15), fetched 2026-12-07: Kabuto, 2017-04-27 12:26 (`$22` use in Overdrive 2) and 20:31 (recollection); Mask of Destiny, 2017-04-27 20:54 (explicitly a hypothesis); TmEE, **2017-04-28 11:22** (all 16 combinations tested, plus the non-contiguous vertical alias); Mask of Destiny, 2017-04-28 17:44 (base address bits). Cite the later test, not the earlier hypothesis, for the table. Board/revision and exact test-program run are not identified: `single-source`.
- `Debug-doc` — [Plutiedev, *VDP debug port*](https://plutiedev.com/vdp-debug), fetched 2026-12-07, general remarks and register-0 §§bits 8–6, 11–9, 14–12. `single-source` documentation; does not establish a per-die matrix.
- `Debug-VA5` — [SpritesMind, *VDP Debug Register — $C0001C*](https://gendev.spritesmind.net/forum/viewtopic.php?t=1206), tristanseifert, 2012-07-27 07:06, named Model 1 VA5 NTSC, with/without Sega CD. `hw-measured` only for the coarse effects explicitly observed there, not the later exact phase/PSG interpretation.
- `Exodus` — `exodus-linux@ec0056151f3ff1c334d09ee375abb30a68fdfec5:Devices/315-5313/`. The timing header comments cite logic-analyser captures of 2012-11-02 and 2012-11-03. Lines re-read for the 2026-11-29 revision were `exodus@08f388f77040af28d16d44fdfbddb73252953161`. The spec pin differs from that tree by a comment and by spacing in the general and rendering units; those units behave the same.
- `ares` — `archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/vdp/`. Status bit 3 was checked against upstream `ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f` and the line matches.
- `BlastEm` — `libretro/blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb`, `vdp.c` / `vdp.h`.
- `GPGX` — `ekeeke/Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/vdp_ctrl.c` and `core/vdp_render.c`. Used for command codes, blank DMA rates, status bit 3, the `$0D` mask, and count-cap SOVR. Not a slot-order oracle.
- `SEGAChips` — `emu-russia/SEGAChips@1b378b45c8f0a88501ba593cc480dc5159149a8d:MDRevisions/Models.md`.
- `Nuked-MD` — `nukeykt/Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078`. Gate-level YM7101 model derived from die photographs (Fritzchens Fritz, ogamespec) and andkorzh's deroute. The board model is an FC1004 build with an NMOS 68000. The 2026-11-29 pass did not reduce it.
- `Nuked-MD sim` — our simulation of that model, 2026-11-30 (VDP-Q). A headless driver ran the unmodified chip models (`vdp.c`, `fc1004.c`, `68k.c`, `z80.c`, `arbiter.c`, `iochip.c`, `tmss.c`, `vram.c`) one half master clock at a time, with the dummy TMSS boot. The 68000 ran short test programs written for this purpose: a register-and-VRAM script interpreter, plus a CRAM-write loop. No game ROM or BIOS was used. Traced signals: VRAM RAS, CAS, OE, WE0/WE1 and address, with the internal H and V counters (`l106`, `l105`), classified by the table regions the test placed in VRAM; and the DAC RGB output, decoded back to CRAM indices through a palette of 64 distinct colours. Configurations: NTSC; V28 and V30; H40 and H32; progressive and interlace mode 2; display on and off. Results are labelled `hw-measured` by die analysis, as `docs/process/CLEAN-ROOM.md` allows. They describe the die-derived model, and their console confirmations are queued in `docs/unknowns/HARDWARE-LAB-QUEUE.md`. The harness and test programs were scratch tooling and are not in the repository. They are described here so the runs can be repeated.
- `Sega TO` — *Sega Technical Overview 1.00*, transcribed as `archived project notes/references/text/segaretro-mega-drive-official/genesistechnicaloverview.txt` (VRAM FILL p. 40, VRAM COPY p. 45).
- `Address Checker` — *Mega Drive/32X Address Checker Spec*, §5.2 "VDP Address Set Value Table", in `genesistechnicalbulletins.txt` of the same folder.
- `jgenesis` — `jsgroth/jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c`, `backend/genesis-components/src/vdp.rs`.
- `Exodus@07fe89d` — `exodus-linux@07fe89d6071f87c66cd763a227a9229534edaa6d:Devices/315-5313/S315-5313_General.cpp`, read for the copy code only.
- `TmEE` — Tiido Priimägi (`TmEE`). Primary posts on SpritesMind, all fetched 2026-12-04: `https://gendev.spritesmind.net/forum/viewtopic.php?t=2188` ("MD VDP color levels"; `p27350`, 2015-10-20, the 8-bit Mode 5 table and the models and channels tested; `p27361`, 2015-10-21, the millivolt list, the probe point, the noise and the test ROMs) and `https://gendev.spritesmind.net/forum/viewtopic.php?t=2189` ("SMS and SMS mode output levels"; `p27367`, 2015-10-22, the Mode 4 levels on MD1 and MD2 with a 952 mV peak; `p37497`–`p37498`, 2022, the loaded and unloaded output). The consolidated 17-tap table with the die-shot description is NESdev `https://forums.nesdev.org/viewtopic.php?p=233530` (`t=18403`, 2019-02-03, fetched 2026-12-04).
- `Plutiedev-ramp` — `https://plutiedev.com/vdp-color-ramp` (fetched 2026-12-04). It carries 8-bit Mode 5 and Mode 4 tables identical to `TmEE`'s, without naming a source, so it is not an independent measurement. It states the normal/shadow/highlight indexing, describes the ladder taps as evenly spaced, and adds a warning, placed under Mode 4, that ramps can vary slightly per component and per VDP revision.
- `SEGAChips-DAC` — `emu-russia/SEGAChips` `VDP/RGB_DAC.md` (commit `c4b90308`, 2022-07-15) and `VDP/Revisions.md`, fetched 2026-12-04. Documentation pages, not code. `RGB_DAC.md` is two unannotated micrographs: a die overview and a strip with three identical blocks beside five pads. It has no text, labels or voltages. `Revisions.md` lists YM7101 rev C, D and E and FC1001 rev C. (`VDP/RGB.md` is the RGB encoder, not the DAC.)
- `SpritesMind-4.7V` — 15 levels from 0.0 to 4.7 V, read to 0.1 V by Eke (`p10063`, 2010-01-08) from HardWareMan's oscilloscope records (`p10040`, 2010-01-07). The capture was DC-coupled, taken directly at the VDP's R and G pins in an RGB-connected console. Thread order suggests it was `TmEE`'s S/H test ROM (`p10034`), but the post does not say so. Source: `https://gendev.spritesmind.net/forum/viewtopic.php?f=22&t=519&start=82` (page 6 of "Megadrive video timings"; posts `p10034`–`p10040` are on the previous page). Eke reposted the table in `t=2188` `p27358`. All fetched 2026-12-04. The console model is not stated.

| # | Claim | Citation | Confidence |
|---|---|---|---|
| 1 | NTSC line is 3420 master clocks in H32 and in normal H40; H40 has 420 pixels, H32 has 342. | Exodus `S315-5313_Timing.cpp` section tables; Kabuto clock paragraph | `hw-measured` |
| 2 | H40 has 210 memory slots and H32 has 171, in the pattern expanded in the slot tables. | Kabuto, "Memory access pattern" | `hw-measured` |
| 3 | One slot is two pixels; a refresh slot is not an external slot; the slot after a refresh is not a DMA source slot. | Kabuto; BlastEm `is_refresh` / `run_dma_src`; ares `tick` | `hw-measured` for the refresh itself, `consensus` for "the next slot is not a source read" |
| 4 | FIFO is 4 deep; a 64 KiB VRAM word takes two slots; CRAM, VSRAM and 128 KiB VRAM take one. | Kabuto DMA-speed section; BlastEm `external_slot`; ares `FIFO::run` | `hw-measured` |
| 5 | Address increments when the word is pushed, not when it is written. | Kabuto, "The VDP ports" | `hw-measured` |
| 6 | 68k→VDP DMA holds the 68000 bus from the second command word until the length hits 0, and the FIFO may still be draining after the release. | Kabuto; BlastEm control-port write; ares `DMA::synchronize` | `hw-measured` |
| 7 | A 64 KiB VRAM fill writes the data-port word as a normal word, then its high byte once per length beat at address XOR 1. | BlastEm `external_slot` fill phase; Kabuto byte-lane note | `consensus` |
| 8 | Copy moves one byte per length beat, two slots, no 68000 bus. | BlastEm copy branch; ares `DMA::copy` | `consensus` |
| 9 | Fast DMA costs about `2.4N+5.6` 68000 clocks, slow DMA `max(2.4N+5.6, 4.7N−6)`. The 2.4 is an empirical fit, not a slot count. Kabuto's fast path loses 10 slots a line (five refresh pairs). | Kabuto | `hw-measured` for the formulas; the inactive sixth refresh is a separate row |
| 10 | External H is internal H >> 1. H40 values are `0x00`–`0xB6` then `0xE4`–`0xFF`, with `0xB6` and `0xE4` one pixel long. H32 values are `0x00`–`0x93` then `0xE9`–`0xFF`, two pixels each. | Exodus internal ranges; Kabuto external summary | `hw-measured` |
| 11 | V blank sets at internal V `0x0E0` (V28) or `0x0F0` (V30) and clears at `0x1FF`. | Kabuto; Exodus; ares `vblankcheck` | `hw-measured` |
| 12 | Non-interlace: NTSC V28 is 262 lines, PAL V28 and PAL V30 are 313, active lines 224 or 240. NTSC interlace is 262/263. PAL interlace field length is not settled (Exodus 312/313 with a TODO; BlastEm and ares always 313). | Kabuto picture-size; Exodus line counts and the PAL interlace TODO | `hw-measured` for non-interlace and for NTSC 262/263; `unknown` for PAL interlace |
| 13 | Interlace external-V bit packing is the three-row table in this spec. | Exodus `GetHVCounter`; BlastEm `get_ext_vcounter` | `consensus` |
| 14 | Interrupts are auto-vectors 6, 4 and 2. | manual, interrupt section | `official` |
| 15 | Vertical IPL is 28 SC (H32, 140 master clocks, 20 68000 clocks) or 40 SC (H40, 162 master clocks, 162/7 68000 clocks) after horizontal sync clears. Horizontal IPL leads horizontal sync by 74 SC (370 master clocks) or 78 SC (312 master clocks). The pending-bit H positions are the event table, and the SC counts are the distance to those positions. | Exodus timing header, captures of 2012-11-02; H40's extra 2 master clocks are the `0x1ED` MCLK/5 pixel | `hw-measured` for the SC counts and the H positions; the master-clock totals are arithmetic on Exodus's per-pixel dividers |
| 16 | Sprite caps are 64/16/256 (H32) and 80/20/320 (H40). The count cap (16/20) sets SOVR. Whether the pixel cap sets SOVR is unknown. | manual (with the 17/21 wording); Kabuto phases; GPGX sets the flag at count == max; Exodus leaves a dot-overflow TODO; ares never sets the flag | `hw-measured` for the caps; `consensus` for count-cap SOVR; `unknown` for pixel-cap SOVR |
| 17 | X = 0 masks the rest of the line only after a sprite with X ≠ 0. | Kabuto phase 3 | `hw-measured` |
| 18 | Priority order is high sprite, high A, high B, low sprite, low A, low B, backdrop. Transparent pixels keep the cell priority for shadow/highlight. | ares `DAC::pixel` and `Layer::patternFetch`; Kabuto S/H | `consensus` |
| 19 | Shadow/highlight operators are sprite colours `0x3E` and `0x3F`, and low-nibble 14 forces normal. | Kabuto; ares `DAC::pixel` | `hw-measured` |
| 20 | CRAM dots are invisible in blanking, and the first visible H40 opportunity is display X = −3. | Kabuto | `hw-measured` |
| 21 | Display-disabled, and deep vertical blank, use the inactive column: former rendering slots become external, and slot 6 becomes a refresh (6/5 refreshes, 204/166 external, 198/161 DMA source). The border is forced a few pixels early. Kabuto's fast path loses 10 slots, not 12. The `0x1FF` line stays on the active column when the display is on. | Kabuto border and "other cycles are access slots"; Exodus inactive-line select; ares slot-6 refresh; BlastEm inactive external; GPGX 198/161 | `hw-measured` for the border and for "refresh continues"; `consensus` of implementations for slot 6 as the extra refresh; Kabuto's 10-slot figure is the dissent |
| 22 | Status bit 3 is vertical blank OR display disabled. Mid-line timing of that OR, the manual's silence, and MAME are still `U-0001`. | Exodus hardware-test comment; ares `io.cpp:157` (same at upstream `1875ec6`); BlastEm `vdp_status`; GPGX status read; manual status diagram; `U-0001` | implement the OR. `hw-measured` as reported by Exodus, `consensus` of the four cores. `unknown` for mid-line and for MAME |
| 23 | 128 KiB mode on a 64 KiB board stores the low byte only, at Kabuto's remap; Genesis 3 uses `a XOR 1`. | Kabuto | `hw-measured` |
| 24 | Debug register bits 6, 7 and 8 force planes as in the bit table, on MD1. | Kabuto | `hw-measured` |
| 25 | TC6158AF shadow/highlight is broken. | SEGAChips `Models.md` | `single-source` |
| 26 | Power-on VRAM, CRAM, VSRAM and the sprite cache are undefined. | `U-0010` | `unknown` |
| 27 | Register `$17` bit 7 clear, followed by a VRAM address command, can crash the machine. | Kabuto | `hw-measured` |
| 28 | FIFO pop delay is 3 slots (BlastEm) or 2 (ares). | BlastEm `FIFO_LATENCY`; ares `FIFO::write` | divergence, test ROM decides |
| 29 | DMA source-read startup delay is 3 slots (BlastEm, FIFO wait test) or a preload of 7 (ares, direct-colour demos). | BlastEm control write; ares second command word | divergence |
| 30 | NTSC V30 counter runs `0x000`–`0x1FF` with no jump, so VINT is once per 512 lines (about 30.7 Hz). Whether the picture stays 262 lines is unsettled. | Kabuto progression cell; Exodus NTSC V30 comment, marked unconfirmed, which also states the slower VINT | `hw-measured` for the counter and therefore the interrupt period; `unknown` for the picture |
| 31 | CRAM read is code `1000` (longword `$00000020`). Code `1100` is an 8-bit VRAM read. Code `0010` cannot be issued. Invalid reads lock the data port. CD4 does not select a write target. | Plutiedev command longwords; GPGX `code & 0x1F` / `code & 0x0F`; Exodus lock-up report; BlastEm debugger freeze | `hw-measured` for the lock-up as reported by Exodus; `consensus` for the code map |
| 32 | A status read clears the two-word command latch. | ares, BlastEm, GPGX, Exodus control-port read | `consensus` |
| 33 | HINT reload-from-`$0A` with no decrement and no pending covers blank lines. The exact V threshold differs. | ares `vtick`; BlastEm `vdp_advance_line`; Exodus hint-advance block | `consensus` for the effect; `unknown` for the boundary |
| 34 | Sprite tiles are column-major (`tile + x·height + y`); H flip and V flip mirror the whole sprite. | Nuked-MD sim (picture and VRAM trace); every core | `hw-measured` (die analysis); `consensus` |
| 35 | Window: OR of the vertical and horizontal tests; `(c ≥ WHP) == RIGT`, `(r < WVP) != DOWN`; column −1 never horizontally windowed; registers latched once per line at H `0x148`/`0x108`. | Nuked-MD gate equations and sim; BlastEm, ares, GPGX | `hw-measured` (die analysis); `consensus` |
| 36 | Window nametable rows are 64 entries (H40) or 32 (H32), 32 rows, no scroll. | Nuked-MD gate equations and sim; BlastEm, ares, GPGX | `hw-measured` (die analysis); `consensus` |
| 37 | Left window with fine-scrolled plane A: the first `f` pixels after the boundary repeat the next two-cell column. | Nuked-MD sim; ares; GPGX | `hw-measured` (die analysis); `consensus` |
| 38 | Interlace mode 2 sprite Y: 10 bits, bias 256 against the doubled line. | Nuked-MD sim; GPGX; ares | `hw-measured` (die analysis); `consensus` |
| 39 | Phase 3 for line `L`: slots 175–209 less E17 of row `L − 1` plus slots 1–4, 6, 10 of row `L` (H40); 143–169 less E14, plus the same six (H32). It starts during the last 17 active pixels of line `L − 1`. | Nuked-MD sim; Kabuto slot table | `hw-measured` |
| 40 | The active/inactive column switches at internal H `0x14F` (H40) / `0x10F` (H32), slot 179 / 147. The first blank row has four sprite fetches (slots 175–178 / 143–146), and the line-511 burst starts at slot 179 / 147 of the `0x1FE` row. | Nuked-MD sim; Kabuto's four fetches | `hw-measured` (die analysis, NTSC V28 only) |
| 41 | Inactive lines (deep blank and display off) have six H40 refreshes (slot 6 added) and five H32 refreshes. | Nuked-MD sim; four cores | `hw-measured` (die analysis); `consensus` |
| 42 | H32 dot X column as tabled; H40 dot column reproduced. H32 burst is `~ ~ s×14 ~ s×12 ~` in the die model and BlastEm, and the slot table follows it since #169; Kabuto has 13/13. | Nuked-MD sim; BlastEm `hslot` 145; Kabuto | `hw-measured` (die analysis) for the column; divergence on E14 (`U-0301`) |
| 43 | VRAM copy starts on CD5 with CD4 set; CD3–CD0 ignored; target VRAM. The documented form is code `110000`. | Sega TO p. 45; Address Checker §5.2; Exodus hardware-test comment; GPGX; Nuked-MD sim | `official` for the code; `hw-measured` for the gating |
| 44 | Copy with CD4 clear: lock-up (Exodus, GPGX comment) versus no write and no lock-up (die model). | as stated | divergence, `U-0300` |
| 45 | NTSC V30: no VSYNC, no vertical blanking, 240 active + 272 border lines on a 512-line raster. | Nuked-MD sim; Exodus comment | `hw-measured` (die analysis) for the VDP outputs; the television picture stays `U-0100` |
| 46 | H32 sprite mask follows the H40 X = 0 rule. | Nuked-MD sim; ares | `hw-measured` (die analysis); `consensus` |
| 47 | X = 0 leaves the DAC at internal H `0x01A` in H40 and in H32. A CRAM write in a slot that starts at `h` reaches the DAC at `h + 2`, so dot X = `h` − `0x018`. The H40 sections (border `0x00D`–`0x019`, active `0x01A`–`0x159`, border `0x15A`–`0x167`) are Exodus's and the die model's. | Exodus timing header; Nuked-MD sim (DAC output against `l106`); Kabuto border widths and X = −3 | `hw-measured` (logic analyser and die analysis agree) |
| 48 | H32 sections: border `0x00C`–`0x019`, active `0x01A`–`0x119`, border `0x11A`–`0x127`, front porch `0x1D2`–`0x1D8`, back porch `0x1F3`–`0x00B`. Exodus has `0x00B`–`0x017`, `0x018`–`0x117`, `0x118`–`0x125`. | Nuked-MD sim; Exodus timing header | `hw-measured` (die analysis) adopted; divergence with Exodus, `U-0304` |
| 49 | Each RGB channel has an on-die 17-tap non-linear DAC ladder (15 Mode 5 taps + 2 Mode 4 taps). Mode 5 Normal uses even taps `L[2c]`, Shadow `L[c]`, Highlight `L[c+7]` (`0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255` from `0`–`951 mV`; Mode 4 `0, 99, 162, 255`). | `TmEE`; `Plutiedev-ramp`; `SEGAChips-DAC` (three identical DAC blocks only) | `hw-measured` (`TmEE`; coarse independent cross-check in claim 50; fine-resolution and per-board checks open in `U-0106`) |
| 50 | `SpritesMind-4.7V` (0.0–4.7 V, 0.1 V resolution, VDP R and G pins) scales to `0, 27, 49, 71, 87, 103, 119, 130, 146, 157, 174, 190, 206, 228, 255`. That is −3 to +3 against `TmEE`, within half a reading step at 14 of 15 taps, and +0.066 V at index 6. `Plutiedev-ramp` notes per-component and per-revision variation without numbers. | `SpritesMind-4.7V`; `Plutiedev-ramp` warning | `hw-measured` (coarse) for the 4.7 V table; `single-source` for the variation note (`U-0106` per channel and per load, `U-0004` per ASIC or revision) |
| 51 | R10 size codes and shared A/B setting; `10` prohibited in the programmer interface. | Genesis Software Manual, printed p. 16, §13; Sega Technical Overview 1.00, §4, SCROLL SIZE | `official` |
| 52 | All 16 Mode-5 plane-size aliases in the new R10 table, including `$20` row mask `$5F`, horizontal `10` row-zero repetition, and oversized-table truncation. | `Plane-tests`, TmEE 2017-04-28 11:22; base-bit explanation, Mask of Destiny 17:44; mathematical address restatement above | `single-source`; named-revision confirmation remains U-0105 |
| 53 | Debug register selection through `$C00018`; register-0 PSG selectors 11–10 are inactive when bit 9 is clear; bit 9 enables selected-volume override. | `Debug-doc`, general remarks and bits 11–9; Kabuto, Debug register bits | `single-source`; exact audio levels and selector reset remain U-0003 |
| 54 | Debug bits 0, 2, 4, 15 are not established no-ops; exact mechanisms of bits 1, 3, 5 and transient/revision effects remain unresolved. | Kabuto v1.5, Debug register bits / Debug register write glitches; `Debug-VA5` coarse observations; U-0003 | `unknown` for omitted effects; HACK-0011 is a project fallback, not a hardware claim |

`genvdp.txt` (Charles MacDonald) was not retrieved. The mirrors tried on 2026-11-29 returned 404 or timed out (`techno-junk.org` via the RHDN mirror and via the Wayback Machine). Register bits that the manual's OCR no longer shows clearly were taken from Plutiedev and checked against ares. Where those three could be compared, they agree on the Mode 5 map used above. MacDonald's text is still a required cross-check for the implementer once a copy is on disk; it is not cited as if it had been read.

Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` was read for this revision, for the quantities in the `GPGX` citation line. Its VDP is scanline-scheduled (emulator census) and is still the wrong oracle for slot order. MAME's `315_5313.cpp` was not in the local `mame-for-ai` tree and was not fetched. MAME is cited only through `U-0001`, and that side was not re-checked.

## Divergences

- **Status bit 3 while the display is off.** The steady-state rule is adopted: the bit is set in vertical blank or while the display is disabled. Exodus attributes the force to hardware tests. ares, BlastEm and Genesis Plus GX agree. Left open in `U-0001`: the manual never says this, MAME was not re-read, and a mid-line toggle is latched in ares (off-to-on waits for an empty FIFO, and that wait is marked precautionary) and immediate in Genesis Plus GX.
- **Inactive refresh count.** The active line has five H40 refreshes (slots 38, 70, 102, 134, 166) and four H32 refreshes. The inactive line adds slot 6 in all four cores. Kabuto measured 10 slots lost on the fast path, which is five pairs and no sixth refresh. Implement the sixth. The test ROM can overturn it. This is not "BlastEm has six refreshes on the active line".
- **H40 master clocks if ares's stretch is counted naively.** 3436 versus the measured 3420. BlastEm's 17 stretched slots on a 210-slot line do sum to 3420. Implement 3420.
- **FIFO latency.** 3 slots (BlastEm) versus 2 (ares).
- **DMA startup.** 3 slots (BlastEm, matches the FIFO wait-state test by that author's note) versus preload 7 (ares, direct-colour demos).
- **DMA source phase.** ares prefetches the source word on non-refresh slots and pops the FIFO on external slots. BlastEm's active line calls the source read with a slot sentinel of −1, which skips the post-refresh block; its inactive line does not. The block stays. The phase under the 2-versus-3 pop latency is what a direct-colour capture has to separate.
- **CRAM/VSRAM fill.** BlastEm reads the next-push ring slot on each generated beat and uses the last FIFO push's target. ares latches the next FIFO position at retirement and uses the live target. See the [fill contract](#fill).
- **NTSC V30 picture.** Counter progression is agreed (no jump, `0x000`–`0x1FF`), and VINT therefore fires once per 512 lines. Kabuto's frame is still a 262-line television picture with a taller active area. Exodus's "no sync, renderer desynchronised" is unconfirmed in Exodus's own comment. The picture is the open half. The interrupt period is not.
- **PAL interlace field length.** Exodus 312 (odd flag clear) and 313 (odd flag set), with the author's own TODO. BlastEm and ares stay on 313 for both fields. Not adopted as fact.
- **Plane-size codes other than the six legal ones.** Superseded for Mode 5 / 64 KiB by `Plane-tests` (all combinations, `single-source`). Kabuto's earlier recollection that vertical `10` is always 32 rows misses the width-32 non-contiguous alias; TmEE's later explicit test resolves that discrepancy. Named-revision confirmation and extended modes remain [U-0105](../../unknowns/U-0105-md-vdp-illegal-plane-size.md).
- **Pixel-cap SOVR.** Count-cap SOVR is adopted. Exodus asks whether a dot overflow sets the same flag. ares never sets it. Unknown.
- **Fast H32 line length.** Kabuto 2736. Exodus EDCLK-input converter 2795. Both carried.
- **Column −1 VSRAM.** Late boards: column 0's pair (BlastEm). Early boards: AND, zero, or unstable AND, varying by console. ares always ANDs words 38 and 39. The late-board rule is the default.
- **Phase-1 scan placement.** Rate is two sprites per slot (Kabuto and ares). Start is +6 slots and the mid-burst hole splits the list 34/46 (Kabuto). ares starts at +4 and has scanned 38 sprites by that hole.
- **HINT reload boundary.** The reload-and-do-not-decrement effect is in ares, BlastEm and Exodus. The V threshold they use is not the same.
- **H32 sprite-burst external slot.** Kabuto's string `~ ~ s×13 ~ s×13 ~` puts E14 at slot 156 (X = 265). The die model and BlastEm put it at slot 157 (internal H `0x123`, X = 267). The table uses slot 157 since #169; Kabuto's slot is noted on the slot-156 row. [U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md).
- **Copy with CD4 clear.** Exodus and the Genesis Plus GX comment: hard lock-up. Die model: no write, VDP keeps working. BlastEm, ares and jgenesis: copy anyway. [U-0300](../../unknowns/U-0300-md-vdp-copy-cd4-clear.md).
- **Window split sampling.** The earlier text said per cell. The die model, BlastEm and ares latch `$11`/`$12` once per line. Settled for per line.
- **H32 picture position.** Die model: active `0x01A`–`0x119`, left border from `0x00C` (14 pixels). Exodus: active `0x018`–`0x117`, left border from `0x00B` (13 pixels). The die value is adopted, because it matches Exodus in H40 to the pixel and is the one the H32 CRAM-dot column needs. Sync, the H blank flag and the counter agree. [U-0304](../../unknowns/U-0304-md-vdp-h32-picture-position.md).
- **H blank clear, H40.** Exodus places the status change at internal `0x00B.5`. Kabuto places the external-counter observation at `0x05`→`0x06`. Those are the same instant described at two resolutions.
- **VDP DAC ramp (`TmEE` 0–951 mV vs `SpritesMind-4.7V` 0.0–4.7 V) and per-component / per-revision variation.** `TmEE`'s millivolt table (`0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255`) and `SpritesMind-4.7V`'s 0.1 V-resolution table (`0, 27, 49, 71, 87, 103, 119, 130, 146, 157, 174, 190, 206, 228, 255`) agree on the 15-tap shared-ladder topology and S-curve shape, differing by −3 to +3 on the 0–255 scale. That is within 0.1 V rounding on 4.7 V everywhere except index 6, which is 0.066 V off. They are not averaged. `TmEE` is adopted because it is the finer measurement, covers all 17 taps and three channels, and was taken at the encoder input. Separately, `Plutiedev-ramp` warns that ramps can differ slightly per RGB component and per VDP revision, whereas `TmEE` published one combined curve across the MD1 and MD2 boards he tested. Bench cross-check and per-channel confirmation stay in [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md); per-ASIC revision differences belong to [U-0004](../../unknowns/U-0004-md-integrated-asic-revision-differences.md).

Removed this revision, because the re-read showed they were not divergences: status-read clearing the command latch (all four cores clear it), and "CD4 makes a write" (it does not).

## Open questions

- Display-disabled status bit 3, narrowed to mid-line timing, the manual's silence, and unreconfirmed MAME. The steady-state OR is the rule above. → `docs/unknowns/U-0001-md-vdp-display-disabled-status.md`
- Slot pattern for mid-line H32/H40, mid-line display-disable, 128 KiB fetches, and Mode 4 → `docs/unknowns/U-0002-md-vdp-slot-schedule-all-modes.md`
- Debug register per die → `docs/unknowns/U-0003-md-vdp-debug-register-per-revision.md`
- ASIC behavioural deltas (shadow/highlight, PAL, timing) → `docs/unknowns/U-0004-md-integrated-asic-revision-differences.md`
- Arbiter refresh versus these slots → `docs/unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md`
- Z80 while DMA holds the 68000 bus → `docs/unknowns/U-0006-md-z80-banked-access-during-vdp-dma.md`
- Power-on RAM and sprite cache → `docs/unknowns/U-0010-md-power-on-undefined-state.md`
- VSRAM population and VRAM map per board → `docs/unknowns/U-0012-md-board-revision-fingerprint-behaviours.md`
- Light-gun latch instant → `docs/unknowns/U-0014-md-light-gun-latch-timing.md`
- PAL versus NTSC beyond "same slots, different line count" → `docs/unknowns/U-0015-md-pal-ntsc-timing-equivalence.md`

## New unknowns to file

1. NTSC V30 picture — [U-0100](../../unknowns/U-0100-md-vdp-ntsc-v30-picture.md)
2. Hardware confirmation of the CRAM/VSRAM DMA-fill word source — [U-0101](../../unknowns/U-0101-md-vdp-cram-vsram-fill-source.md)
3. FIFO pop delay and DMA startup — [U-0102](../../unknowns/U-0102-md-vdp-fifo-and-dma-startup-delay.md)
4. Settled 2026-11-29. A status read clears the command latch. Not filed.
5. Level-4 acknowledge clearing a pending vertical interrupt — [U-0103](../../unknowns/U-0103-md-vdp-level4-ack-clears-vint.md)
6. Register `$17` bit 7 flag — [U-0104](../../unknowns/U-0104-md-vdp-dma-source-high-flag.md)
7. Plane-size alias confirmation per revision / extended modes — [U-0105](../../unknowns/U-0105-md-vdp-illegal-plane-size.md)
8. Shadow/highlight analog gains — [U-0106](../../unknowns/U-0106-md-vdp-shadow-highlight-gain.md)
9. Register `$00` bit 0 in Mode 5 — [U-0107](../../unknowns/U-0107-md-vdp-reg00-bit0-mode5.md)
10. Register `$0C` interlace code `10` — [U-0108](../../unknowns/U-0108-md-vdp-interlace-code-10.md)
11. Sprite cache versus an odd byte write in 64 KiB mode — [U-0109](../../unknowns/U-0109-md-vdp-sprite-cache-odd-byte-64k.md)
12. H32 sprite mask — [U-0110](../../unknowns/U-0110-md-vdp-h32-sprite-mask.md)
13. Read-code DMA, or a copy aimed at CRAM/VSRAM — [U-0111](../../unknowns/U-0111-md-vdp-dma-read-and-nontarget-copy.md)
14. Control-write window during a VRAM prefetch — [U-0112](../../unknowns/U-0112-md-vdp-prefetch-control-and-window.md)
15. Mode 4 slot list and DMA across the mode switch — [U-0002](../../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md)
16. Column −1 VSRAM on early boards, and in H32 — [U-0113](../../unknowns/U-0113-md-vdp-column-minus-one-vsram.md)
17. Sixth refresh on an inactive line — [U-0114](../../unknowns/U-0114-md-vdp-inactive-line-sixth-refresh.md)
18. PAL interlace field length — [U-0115](../../unknowns/U-0115-md-vdp-pal-interlace-field-length.md)
19. CD4 beyond destination select — [U-0116](../../unknowns/U-0116-md-vdp-cd4-beyond-destination.md)
20. Pixel-cap SOVR — [U-0117](../../unknowns/U-0117-md-vdp-pixel-cap-sovr.md)
21. Fast H32 line length — [U-0118](../../unknowns/U-0118-md-vdp-fast-h32-line-length.md)
22. HINT reload boundary — [U-0119](../../unknowns/U-0119-md-vdp-hint-reload-boundary.md)
23. First line of vertical blank slot list — [U-0002](../../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md)
24. Sprite index of 80 or more — [U-0128](../../unknowns/U-0128-md-vdp-sprite-index-beyond-79.md)
25. Phase-1 sprite scan start (34 vs 38) — [U-0129](../../unknowns/U-0129-md-vdp-phase1-scan-start.md)
26. HV counter and status values at reset — [U-0010](../../unknowns/U-0010-md-power-on-undefined-state.md)
27. VRAM copy with CD4 clear: lock-up or no-op — [U-0300](../../unknowns/U-0300-md-vdp-copy-cd4-clear.md)
28. H32 sprite-burst external slot (Kabuto 156, die model 157) — [U-0301](../../unknowns/U-0301-md-vdp-h32-burst-external-slot.md)
29. Phase 3 writes the sprite line buffer while the previous line's last 17 pixels are still being shown — [U-0302](../../unknowns/U-0302-md-vdp-phase3-linebuffer-overlap.md)
30. Console confirmation of the die-model results of 2026-11-30 (VDP-Q) — [U-0303](../../unknowns/U-0303-md-vdp-die-model-console-confirmation.md)
31. H32 picture position against the H counter (die model `0x01A`, Exodus `0x018`) — [U-0304](../../unknowns/U-0304-md-vdp-h32-picture-position.md)


## Test expectations

Each row is a behaviour an implementation test must pin. "Nemesis FIFO" means the VDP FIFO Testing ROM (test-rom census §2.1). "Nemesis sprite" means the Sprite Masking and Overflow Test ROM. Neither ROM is in this repository; they are named by the census. A "self-measuring ROM" stores results in save RAM against the HV counter, per `U-0002`'s settlement note, and is run on at least one MD1 and one MD2.

| behaviour | oracle | confidence the test inherits |
|---|---|---|
| Slot order, external-slot X, FIFO full/empty timing, read prefetch, DMA startup | Nemesis FIFO, on hardware and against this spec's tables | `hw-measured` |
| Fill first word, fill byte lane, copy byte lane, CRAM/VSRAM fill source | Nemesis FIFO | `hw-measured` |
| DMA 68000-clock formulas | Self-measuring ROM: length sweep, HV timestamps, compare to `2.4N+5.6` and `4.7N−6`. Do not add 5.6 again on top of a model that already has startup. | `hw-measured` if it matches Kabuto |
| Inactive DMA source slots | Same ROM, display off and deep VBlank separately, H40 and H32. Four-core expectation: 198 and 161 source words a line. Kabuto's fast path: 10 slots lost (200 H40 if the only difference is the sixth refresh). | `unknown` until the count; the adopted default is the four-core map |
| Sprite caps, count-cap SOVR, X = 0 mask, H32 and H40. Pixel-cap SOVR is recorded, not assumed. Phase-1 window: a SAT rewrite in the slot between the 23-sprite and 11-sprite runs leaves the first 34 sprites alone. | Nemesis sprite | `hw-measured` for the caps and the mask; `unknown` for pixel-cap SOVR until the ROM says |
| Direct-colour CRAM dots at the external-slot X column | Direct-colour DMA captures (census §2.1). No packaged golden. | `hw-measured` via capture |
| HV counter, both regions, V28/V30, both interlace modes, the single-pixel H40 values | Self-measuring ROM reading `$C00008` in a tight loop | `hw-measured` once it matches the tables |
| Status HBL/VBL/ODD/VINT edges | Same ROM. VINT pending at internal H `0x000`→`0x001`. The IPL distance is 20 68000 clocks (H32) or 162/7 (H40), not 28 or 40. HINT leads HSYNC by 370/7 or 312/7 68000 clocks, not 74 or 78. | `hw-measured` once it matches |
| NTSC V30 VINT period | Same ROM. One pending edge per 512 lines, about 30.7 Hz. The picture lock is a separate observation. | `hw-measured` for the period if the counter matches |
| Display-disabled bit 3 | The `U-0001` ROM, plus a mid-line toggle of `$01` bit 6 in both directions with status sampled against HV. Steady state under this spec: bit 3 set for the whole time the display is off, including active lines. Record whether off-to-on waits for an empty FIFO. | the force is `consensus` plus Exodus's hardware-test comment; mid-line stays `unknown` until the ROM |
| PAL interlace field length | Self-measuring ROM on a PAL console. Count internal-V steps on each field, interlace mode 1 and mode 2. | `unknown` until counted. 312/313 is not the pass condition by itself |
| Fast H32 line length | Same ROM, `$0C` = `$80`. 2736 versus 2795 master clocks. | `unknown` until counted |
| Command codes | CRAM read longword `$00000020` returns CRAM. Code `1100` returns one VRAM byte at address XOR 1. An invalid read does not complete. A write with CD4 set still hits the low-four-bit target. | `hw-measured` if it matches Exodus's lock-up report and the code map |
| Vertical-border open (V30 then V28) | Self-measuring ROM plus a capture. 243 active lines, HINT not reloaded | `hw-measured` if it matches Kabuto |
| 128 KiB byte-DMA remap, Model 1 formula and Genesis 3 formula | Self-measuring ROM, two boards | `hw-measured` |
| Debug register bits 6–8 and 12–14 | Only on a board that matches Kabuto's MD1 notes. Do not fail a Genesis 3 for a different `$C0001C`. | `hw-measured` on MD1, `unknown` elsewhere (`U-0003`) |
| Shadow/highlight operators `0x3E`, `0x3F`, low-nibble 14 | A small ROM and a capture. Canonical `VID2` hashes the digital `PixelCode` + gain symbol (ADR-0005 §3/§6), independent of DAC voltages. | `hw-measured` for the operator choice |
| Video DAC profile (`DacProfile`) projection | Verify the 8 normal, 8 shadow and 8 highlight levels per channel against `TmEE`'s 15-tap Mode 5 table (`L[2c]`, `L[c]`, `L[c+7]`) and confirm Shadow(7) == Highlight(0) and Highlight(7) == Normal(7). Bench cross-check on identified MD1 and integrated-ASIC boards remains `U-0106` / `U-0004`. | `hw-measured` (`TmEE`; coarse independent cross-check, claim 50) |
| Power-on RAM | `U-0010` ROM. The seeded pattern is a test fixture. | `unknown` |
| Overdrive 2 | Runs if slots, DMA, the debug register and shadow/highlight are right. PAL. About 30% of MD1 boards fail it for silicon reasons (`U-0003`), so a failure on a simulated early 315-5313 is not automatically an emulator bug. | `hw-measured` as a suite, not as a single assertion |
| Mode 4 boot of a Master System game through the Power Base Converter | Picture roughly right. Slot-accurate Mode 4 is not required for that bar, and this spec does not claim it. | `single-source` |
| Sprite tile order and flips | A 4 × 3 sprite with one colour per tile and corner markers, unflipped, H, V, HV: column-major, whole-sprite mirror | `hw-measured` (die analysis) |
| Window test, layout and latch | WHP/RIGT/WVP/DOWN cases: left 10 cells; right from cell 10 plus top 5 rows; left plus bottom from row 10; RIGT with WHP = 0; WHP = 31. Row-coded window nametable: entry 64 (H40) or 32 (H32) on row 1. Plane-A scroll does not move the window. A `$11` write mid-line applies from the next line (gate equations; not yet simulated). | `hw-measured` (die analysis) |
| Left-window edge sliver | WHP = 5, plane-A hscroll 3: X = 80–82 show plane pixels 93–95, X = 83 onward correct; right window: no sliver | `hw-measured` (die analysis) |
| Interlace mode 2 sprite Y | Y = 296 on field line 20 of both fields; Y = 257 on doubled line 1; Y = 128 off-screen | `hw-measured` (die analysis) |
| First blank line and line `0x1FE`/`0x1FF` schedule | Four sprite fetches at slots 175–178 (143–146) then inactive; inactive through slot 178 (146) of the `0x1FE` row, active from 179 (147). Sweep FIFO writes across those slots and count accepted pops. | `hw-measured` (die analysis) until a console sweep |
| Horizontal picture position | One line, backdrop, plane A with distinct tiles in cell columns 0 and last. Cell column 0 at internal H `0x01A`–`0x021` in both modes; picture ends `0x159` (H40) / `0x119` (H32); borders `0x00D`–`0x019` / `0x15A`–`0x167` (H40) and `0x00C`–`0x019` / `0x11A`–`0x127` (H32). A CRAM write in the slot at `0x015` shows at `0x017`. On hardware: a CRAM write timed by the HV counter, captured against HSYNC. | H40: `hw-measured` (Exodus and die analysis); H32: `hw-measured` (die analysis), `U-0304` |
| H32 external-slot X column | CRAM-write loop: dots at the H32 table X values, E14 at 267 | `hw-measured` (die analysis); `U-0301` for the console |
| Copy command code | Code `110000` and `110001` copy; `100001` does not write. A CD4-clear copy does not lock the test harness (lint event). | `official` + die analysis; `U-0300` |
| NTSC V30 outputs | No VSYNC; no blanked line; 240 drawn + 272 border lines per 512-line field | `hw-measured` (die analysis) |

A test that encodes BlastEm's 3-slot FIFO delay or ares's preload of 7 must be tagged `single-source`, not `hw-measured`. A test that encodes "bit 3 follows vertical blank only" contradicts this spec. A test that encodes the inactive sixth refresh is the adopted default and is `consensus`, not `hw-measured`, until the slot-count ROM agrees with it.

## What was not in the sources

- Charles MacDonald's `genvdp.txt` and `smstech.txt` were not opened. See the citation note.
- Nuked-MD was not reduced in the 2026-11-29 pass. The VDP model is gate-level (`vdp.h` starts from flip-flops), and using it as a number source without a simulation trace would be invention. The 2026-11-30 VDP-Q revision ran that simulation trace (`Nuked-MD sim`). Every number taken from the model comes from a trace or from a gate equation read in `vdp.c`, never from a guess about the netlist.
- SEGAChips `VDP/FSM.md`, `CRAM.md` and `BGLogic.md` are die floorplans with almost no English behaviour. They were not used for timings. `MDRevisions/Models.md` was used for the chipset table.
- No test ROM was executed for this spec.

## Revision history

### 2026-12-07 — plane-size aliasing and debug subset (reference 364)

Spec-only research by Codex. Replaced the six-size rejection with the complete
16-combination public test table, byte-address equations and explicit vectors.
The newly retrieved test report lacks named hardware, so prohibited aliases
are `single-source`, not `hw-measured`; no plane hypothesis is needed under
project confidence policy. Narrowed U-0105 to revision/extended-mode questions.
Added debug selection scope, inactive PSG-selector neutral values and the
active audio effect. No broad safe ignore mask was found. Registered proposed
HACK-0011 for normal-play omission of unresolved register-0 bits, with strict
stops and known hazardous effects explicitly retained in U-0003. Runtime
implementation remains a separate task, including PSG integration.

Read only public manuals, hardware-test forum prose and hardware notes for
this pass: official manual p. 16 and Technical Overview §4 (archived desk text),
`Plane-tests` page 2, `Debug-VA5` pages 1–2, Kabuto v1.5, `Debug-doc`,
Plutiedev register reference, and MDDC *MD VDP Research thread* (selector lead).
No emulator source was opened; no ROM was downloaded or executed. No exact
per-revision plane sweep, harmlessness proof for `$803F`, or capture of reference 364's
raw debug word was found.

Cross-family review corrections: distinguish current silent `$8015`
acceptance from the proposed full-mask strict boundary. HACK-0011 stays
`proposed` until the implementer gates those bits. Qualify port-map/read
observations so selector-15 readback remains U-0003; name the existing
renderer test and session fault mapping that implementation must update.
Only this project's code was inspected to verify its current mask; no
other emulator's source was opened.


### 2026-12-07 — observation timing qualifications (A0-obs)

Clarified that the vertical-blank latch transition at the V-counter increment
and VINT pending at H `0x000`→`0x001` are separate anchors, using existing claims
11 and 15. No external reference source was reopened and no hardware claim was
upgraded. The observation contract
uses captured line anchors and rates projection separately: normal H32/H40 use
the cited dwell/counter mappings (H32 retains U-0304), fast H40 permits timing-dot
projection only, and fast H32 remains unprojected under U-0118. A port-acceptance
event is not a later FIFO destination commit; the three-slot pop delay remains
`single-source` under U-0102.


### 2026-12-04 — VDP DAC output levels (`U-0106` / frontend Q46)

Clean-room research pass for the MD VDP video DAC output levels (normal, shadow, highlight, and Mode 4 taps). No other emulator's source code was read. Sources directly retrieved: `TmEE` (`https://forums.nesdev.org/viewtopic.php?t=18403#p233530` and `t=25155`), `Plutiedev-ramp` (`https://plutiedev.com/vdp-color-ramp`), `SEGAChips-DAC` (`emu-russia/SEGAChips` `VDP/RGB_DAC.md`, `RGB.md`, `Revisions.md`), archived project notes `knowledge/platforms/sega-mega-drive.md` (which carried only a MAME 0.289 normal-mode capture `MD_DAC = [0, 52, 87, 116, 144, 172, 206, 255]` with no S/H levels and no hardware universality claim), archived official Sega manuals (`Genesis Technical Overview 1.00`, `Genesis Software Manual`, 1991 Japanese manual, MD1/MD2 service manuals — no DAC voltages published), Kabuto's hardware notes, RasterScroll, GameTechWiki, Exodus TechDocs, and ASSEMblergames `t=41397`. Sources blocked on direct fetch: `gendev.spritesmind.net` (`t=2188`, `t=2189`, `t=519&start=60`, HTTP 403; `web.archive.org` offline), Console5 `315-5313` (HTTP 403), and Sega-16 `showthread.php?31789` (HTTP 404). Added [Video DAC output levels](#video-dac-output-levels), claims 49–50, the `TmEE` vs `SpritesMind-4.7V` divergence note, and a `DacProfile` test row; narrowed `U-0106` to bench cross-checking and per-channel / per-revision verification (`U-0004`).

Cross-family review, same day: SpritesMind `t=2188`, `t=2189` and `t=519` (page 6) answered a direct fetch, and NESdev answered through `viewtopic.php?p=233530`. Corrections from the primary posts: the 4.7 V table is HardWareMan's in-circuit VDP-pin capture read by Eke, not an unloaded pin. It is now an independent coarse cross-check rather than a search-summary lead. It matches at 14 of 15 taps, not 13, and only index 6 is off. The curve depends on the board load. The millivolt readings are noise-centred, not 1 mV-accurate. `SEGAChips-DAC` is unannotated, so the pad labels are ours. The ratio column was rounded unevenly at taps 1 and 14. The tap-2 value is a decision (52) with reasons. The projection paragraph is labelled as a project decision.

### 2026-11-30 — VDP-H40: active start and DAC origin

Raised by the implementation round: the VDP-Q sentence "dot X = (internal H of the slot) − `0x018`" was read as "the H40 picture starts at `0x018`", which conflicts with the `0x01A` of [Horizontal sections](#horizontal-sections). Re-checked against Nuked-MD `594ca2a` with a new run of our headless driver (`Nuked-MD sim`; unmodified chip models; own test programs: one line of backdrop, plane A, marker tiles in the first and last cell columns, and the CRAM-write loop; DAC RGB, `o_hsync`, status bit 2, VRAM RAS and address sampled against `l106` twice per pixel), Exodus `07fe89d` (`S315-5313_Timing.cpp` header, the same tables as the spec pin) and Kabuto's notes (borders, H40 X = −3). All were read under a temporary directory, which was deleted afterwards. Results:

1. H40: the die model puts X = 0 at internal H `0x01A`, exactly where Exodus does, and every H40 section edge matches Exodus. The `0x018` in the dot formula is the slot start (`0x015` for E1) plus a two-pixel write-to-DAC delay, measured from `0x01A`. There was no conflict in the hardware data, only an ambiguous sentence. The old H40 section table stands. The VDP-Q sentence is rewritten, and the coordinate paragraph at the top now defines X against the DAC.
2. H32: the die model puts X = 0 at `0x01A` too, with borders `0x00C`–`0x019` and `0x11A`–`0x127`. Exodus's H32 table is two pixels earlier (`0x018`) with a 13-pixel left border. The die rows replace the H32 table as the default, and Exodus's are kept beside them as a divergence (U-0304). The H32 X column was already die-derived and is unchanged. It now agrees with the H32 section table, which it did not before.
3. Unchanged and re-confirmed on the die model: H blank status edges, HSYNC position, counter jumps, the slot origin (`H` fetch RAS at `0x1E9`) and both X columns.

Corrected in place: the coordinate paragraph, the H40 and H32 X-column sentences, the H32 section table, the CRAM-dot implementation sentence, and the H counter event notes. Also brought in line with the H32 table as reference 169 left it (E14 at slot 157): the slot-schedule paragraph, the H32 X-column row 14, claim 42 and the U-0301 divergence line, which still said the table kept Kabuto's slot 156. New claims 47–48, one divergence, one test row, new unknown U-0304.

### 2026-11-30 — VDP-Q: implementation questions (prior discussion F2/F4, reference 164)

Spec-side research for the questions the part-1 and part-2 reviews raised. References read: Nuked-MD `594ca2a` (gate equations, and a simulation trace, `Nuked-MD sim`), BlastEm `1935a966`, Genesis Plus GX `2499cd3`, ares `1875ec6`, jgenesis `c00da91`, Exodus `07fe89d` (copy code only), the Genesis Software Manual, the Sega Technical Overview 1.00 and the Address Checker Spec. All were cloned under a temporary directory, which was deleted afterwards. Answers:

1. Sprite tile order: column-major; flips mirror the whole sprite (Sprites). Die analysis plus consensus.
2. Window width and scroll: rows of 64 (H40) or 32 (H32) entries, never scrolled. The exact WHP/RIGT/WVP/DOWN test and its edge cases are given, and the left-window sliver is restated correctly (`$11`/`$12`, Planes and the window).
3. Splits combine by OR; the vertical test fills the line. Latched once per line, not per cell.
4. Interlace mode 2 sprite Y bias is 256 against the doubled line.
5. Phase 3 uses the 34 (H40) or 26 (H32) burst slots of the previous row and slots 1–4, 6, 10 of its own row. It starts during the previous line's last 17 active pixels.
6. VRAM copy: CD5 + CD4, CD3–CD0 ignored, documented code `110000`. CD4 clear: divergence (`U-0300`).
7. First blank line and the line-511 prefetch: the schedule switches at slot 179 (H40) or 147 (H32), so the first blank row has four sprite fetches and the `0x1FE` row turns active for its last 31 (24) slots. The inactive sixth refresh is confirmed on the die model. NTSC V30 outputs no VSYNC and no vertical blanking. The H32 mask uses the H40 rule. H32 external slots have an X column. The die model and BlastEm put E14 at slot 157; that is proposed, not applied to the table (`U-0301`).

Corrected in place: the window "sampled per cell" sentence; "the first window cell repeats" (it is the first plane-A cell after the window); the copy text that called a CRAM/VSRAM copy undefined. Annotated, not changed: the H32 table's E14 row. New unknowns U-0300 to U-0303.

### 2026-11-29 — review pass

Revised in place against `docs/research/reviews/spec-vdp-review-muse.md`. Sources re-read under a temporary tree (deleted after the edit): archived ares reference `f14ca4059`, upstream ares `1875ec6` for the status-bit line, Exodus `08f388f` (the spec pin `ec00561` differs by a comment), BlastEm `1935a966`, Genesis Plus GX `2499cd3`, Kabuto's hardware notes, and Plutiedev's command page. MAME's `315_5313` was not in the local tree and was not fetched. `genvdp.txt` was still not opened.

Adopted, because the re-read confirmed the review: CRAM read is code `1000` and `0010` cannot be issued; the 8-bit VRAM read is code `1100`; invalid reads lock the data port; CD4 is not a write select; status bit 3 is vertical blank or display disabled; the IPL figures are serial clocks (H40 VINT is 162 master clocks, not 160 and not 40 68000 clocks); inactive lines, including deep vertical blank, use the third column and slot 6 is a refresh in all four cores; DMA source reads are not tied to `~` slots; phase 1 is two sprites per slot for 40 slots (H40), not two per pixel for 40 pixels; a status read clears the command latch; blank lines reload the horizontal counter.

Not adopted as settled hardware, with the reason left next to the claim: PAL interlace 312/313 (Exodus only, and Exodus has a TODO; BlastEm and ares stay on 313); Kabuto's 2736-master-clock fast H32 (kept beside Exodus's 2795); Kabuto's 10 lost fast-DMA slots (kept as the dissent against the sixth refresh, so that refresh is `consensus`, not `hw-measured`); pixel-cap SOVR (downgraded to `unknown`); ares's unconditional column-−1 AND (late boards use column 0). The active slot tables, horizontal dwell sums, register bit maps other than the `$0D` bit-6 sentence, priority, shadow/highlight, sprite caps, DMA byte lanes and the 128 KiB remap were left as the review found them.
