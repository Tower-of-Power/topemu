<!-- SPDX-License-Identifier: MPL-2.0 -->
# S-SG-VDP · Discrete TI video on SG-1000 and SC-3000

Draft for M-SMS Phase 7, reference 373. Stage 1 research by Codex, 2026-12-08. A separate implementer owns stage 2. Scope is the discrete **A** family. The 9918A generates NTSC composite. The 9928A generates 60 Hz component video, the 9929A 50 Hz component video. Sega identifies the latter on its PAL SC-3000. Component here means Y, R−Y and B−Y before the encoder. See [system board profiles](system.md) for revisions. [TI] §§1, 3.4, 3.7 and [SC service] §§4-1/2 (`official`).

## Host transactions and registers

At decoded $BE, read or write VRAM data. At $BF, read status or write a two-byte command, low byte first. For an address, byte two supplies A13:8 in bits 5:0. Top bits 00 set up reading, 01 writing. For a register, byte one is the value and byte two is $80 OR register index. Only three index bits are required. The SC-3000H 9929 ignored the other bits 6:3 for register selection. A completed command, status read or data access makes the next control write start a new pair. [TI] §§2.1.1–5 (`official` for standard transactions), [SC notes] §6 (`hw-measured` for index alias), [Young] §§2.1–3 (`single-source` for aborted pairs).

There is one 14-bit auto-increment address and a one-byte read buffer. Read setup schedules the addressed byte and advances once. Once the transfer completes, the first data read returns that byte and schedules the next refill. Write setup leaves the address at the requested byte. Each data write stores, increments and copies the CPU byte to the buffer. After $3FFF comes zero. A status read samples the flags before acknowledging them. In one reference model the first control write already changes the low address, and even a register command updates the address. [TI] §§2.1.3–5 (`official` for sequential transfer), [Young] §§2.1–3, [VDP model] lines 165–211, 322–350 (`single-source` for address side effects), [SC notes] §6 (`hw-measured` for write echo).

| Register | Interpretation | Evidence |
|---|---|---|
| R0 | D1 selects Graphics II when the other mode bits are clear. D0 enables external video/keying. On the 9918A transparent planes can expose an external input. 9928A/29A provide external keying signals for external circuitry. | [TI] §§2.1.7, 2.2.1, 3.5 (`official`) |
| R1 | D7 DRAM organisation (0 = 4 KiB chips, 1 = 8/16 KiB per TI), D6 display enable, D5 frame IRQ enable, D4 Text, D3 Multicolour, D2 reserved, D1 large sprites, D0 magnification. Clearing display enable shows backdrop. | [TI] §§2.1.5, 2.2.2 (`official`) |
| R2 | D3:0 provide A13:10 of the name table, 1 KiB alignment. | [TI] §2.2.3 (`official`) |
| R3 | In Graphics I all bits provide A13:6 of the colour table. In Graphics II D7 supplies A13, D6:0 affect addressing. | [TI] §§2.2.4, 2.4.2 (`official` for documented layout), [Young] §3.3 (`single-source` for masks) |
| R4 | D2:0 provide A13:11 of pattern table except Graphics II, where D2 supplies A13. | [TI] §§2.2.5, 2.4.2 (`official`) |
| R5, R6 | R5 D6:0 provide sprite attribute table A13:7. R6 D2:0 provide sprite pattern table A13:11. | [TI] §§2.2.6–7 (`official`) |
| R7 | D7:4 text foreground. D3:0 backdrop/border and text background. Colour zero passes to the next visible plane. With every plane transparent and external video disabled, output black. | [TI] §§2.2.8–9, 2.4 and table 2-3 (`official`) |

The DRAM organisation bit controls row/column multiplexing. With 16 KiB physically fitted, selecting 4 KiB organisation need not mirror addresses every 4 KiB. On MacDonald's SC-3000H, reading with the opposite setting permuted addresses. The reported column AD0…6 carry VA0…5,VA12 in 4 KiB mode and VA0…6 in 16 KiB mode. Row AD0…6 carry VA6…11,VA13 and VA7…13 respectively. Apply the same mapping at read and write. [Young] §2.1 (MacDonald’s 9929A pin mapping, `hw-measured` on that machine), [TI] §2.2.2 (`official` for register meaning).

## Pattern plane

The mode bits below are in **physical register order R1.D3, R0.D1, R1.D4** (TI M2, M3, M1). Mode numbers follow the project's SMS convention. Name entries are single bytes. Pattern bits run most significant first. Transparent pattern pixels reveal the backdrop. [TI] §§2.2–2.4 (`official`), [SMS legacy] for numbering.

| Mode / bits | Display rule | Evidence |
|---|---|---|
| 0 Graphics I / 000 | 32 × 24 cells. Index pattern by name × 8 + row within tile. One colour byte per group of eight names, indexed by name ÷ 8 (integer). Set bits use high nibble, clear bits low. Sprites enabled. | [TI] §2.4.1 (`official`) |
| 1 Text / 001 | 40 × 24 names. Each row emits the left six bits of the eight-bit glyph, with R7 colours. No sprites. TI timing gives 19 dots left border and 25 right, versus 13 and 15 in graphics, so text starts six dots to the right of graphics. | [TI] §2.4.4, table 3-3 (`official`) |
| 2 Graphics II / 010 | 32 × 24 cells. With R3 low seven and R4 low two bits set, each 64-line third adds $800 to the pattern and colour offsets. Within the page add name × 8 + (line modulo 8) to each base. One colour byte per eight horizontal pixels. Sprites enabled. | [TI] §2.4.2 (`official`) |
| 3 Multicolour / 100 | 32 × 24 names. At pattern base + name × 8 + ((line ÷ 4) modulo 8), high nibble fills four left pixels, low nibble four right pixels, repeated on four lines. Effective background is 64 × 48 blocks. Sprites enabled. | [TI] §2.4.3, fig. 2-14 (`official`) |

For partial Graphics II masks, a model of 99xx gates colour byte address lines A12:6 with R3.D6:0 and pattern A12:11 with R4.D1:0. It additionally gates pattern A10:6 with R3.D4:0 on 99xx but leaves them available on 91xx. Young describes the independent pattern page enables. The ordinary full-size layout is unaffected. Mixed mode bits and cross-table coupling on identified Sega boards require a separate test. [VDP model] lines 229–235, 443–447, [Young] §§3.3, 3.5–7 (`single-source`), [U-0526].

## Sprites, status and interrupt

* 32 four-byte records in priority order (lowest index in front). Bytes give Y, X, pattern, and colour/control. Y stores the first visible line minus one ($FF starts at line 0). $D0 ends processing before that record. Attribute D7 subtracts 32 from X. D3:0 supply one colour for set bits. Transparent colour and clear pattern bits pass the pixel underneath. [TI] §§2.4, 2.4.5 (`official`).
* Size selects 8×8 or 16×16 source pixels. The latter clears the low two pattern-index bits and uses four consecutive 8×8 patterns in top-left, bottom-left, top-right, bottom-right order. Magnification repeats each source pixel twice on both axes at unchanged origin. A large magnified sprite spans 32 lines and dots. [TI] §2.4.5 (`official`).
* On a line select the first four vertically eligible records. Later records cannot draw or cause coincidence on that line. Transparent colour, blank pattern and horizontal clipping still consume a slot. If a fifth is encountered with frame flag clear, latch D6 and the first excluded index (zero-based) in D4:0. D6 alone never requests an interrupt. [TI] §§2.3.2–3, 2.4.5 (`official`), [Young] §4.3 (`single-source` for eligibility edge cases).
* With D6 clear, D4:0 has no documented overflow meaning ([TI] §2.3.3, `official`). For deterministic reads follow the [VDP model] lines 195–203, 543–565, 640–646 and 771–772 (`single-source`). Its reset status byte is zero and its separate sprite index starts at 31. Evaluation records the last entry examined, including a $D0 terminator (31 after a full scan). While D6 is clear, the completed sprite scan publishes that index in D4:0. A status read returns the old byte and leaves the current index in D4:0 for the next read.
* D5 latches when set pattern pixels of two active sprites coincide. TI includes transparent-colour sprites and sprites partially or wholly offscreen. Overlap with the background or an excluded fifth sprite does not qualify. Render priority cannot hide a valid coincidence from status. [TI] §§2.3.2, 2.4, 2.4.5 (`official`).
* D7 latches at the end of the last active line independently of enable. /INT is low while D7 and R1.D5 are both set. Changing enable while a flag is pending changes the level. CPU interrupt acceptance leaves the flag pending. Reading status returns it then clears D7/D6/D5 and releases the interrupt. A later eligible event can set a flag again. Status read at the frame edge can miss F. Exact ordering is [U-0525]. [TI] §§2.1.6, 2.3 (`official`).

## Raster and access windows

At nominal 10.738635 MHz the dot clock is 5.3693175 MHz. Each line is 342 dots or 684 input clocks (63.70 µs). The 9918A/9928A frame is 262 lines, about 59.923 Hz. The 9929A frame is 313 lines, about 50.159 Hz. Both draw 192 lines, noninterlaced. For a 9918A CPU clocked by its ÷3 output this is exactly 228 T-states/line. Keep a separate oscillator for the PAL SC CPU. [TI] §§3.2, 3.6, table 3-3, [SC service] §4-1 (`official`, rates derived).

CPU port strobes and completion of the underlying VRAM access are distinct events. TI budgets approximately 2 µs preparation plus a wait for a free memory cycle (about 372 ns per memory cycle). Treat the numbers as access bounds for software. A uniform eight-microsecond delay would discard the mode and phase dependence. [TI] §2.1.5, table 2-2 (`official`).

| Raster condition | Longest quoted wait for a CPU opportunity | Total transfer budget |
|---|---|---|
| Active Graphics I or II with sprites | 16 memory cycles, 5.95 µs | 2–8 µs |
| Active Text | 3 memory cycles, 1.1 µs | 2–3.1 µs |
| Active Multicolour | 4 memory cycles, 1.5 µs | 2–3.5 µs |
| Display disabled in R1 | Effectively zero | About 2 µs |
| Vertical refresh | Effectively zero in TI's specified 4.3 ms interval following the frame interrupt | About 2 µs |

Table authority is [TI] §2.1.5 (`official`). The 4.3 ms interval is a published fast-transfer budget. Horizontal blank still includes sprite/refresh work. The exact dot-by-dot opportunities, arbitration after a premature write and PAL fast-interval endpoints remain [U-0525]. [Timing reconstruction] “TMS9918”, [VATT] (`single-source` for extrapolation to SG boards).

External /RESET low for at least 3 µs synchronizes counters/clocks and clears R0/R1 and status flags. VRAM refresh stops while reset is asserted and resumes with the display blank after release. Software initializes table bases, palette indices and VRAM. A hardware all-zero image of VRAM, R2–R7, address or prefetch buffer has not been established. [TI] §§2.1.7, 2.3 (`official`), [system cold state](../../unknowns/U-0524-sg-cold-state.md).

## Palette and signal levels

The palette is fixed. TI's normalized levels below are relative to the black-to-white swing. For the 9918A columns give luma and chroma amplitude (hue also depends on phase). For 9928A/29A the three columns describe output levels with colour-difference neutral at 0.47. These are nominal chip outputs. [TI] table 2-3 (`official`).

| Index | Colour | 9918A Y / chroma | 9928A/29A Y / R−Y / B−Y |
|---|---|---|---|
| 0 | Transparent | underlying plane | underlying plane |
| 1 | Black | 0 / 0 | 0 / .47 / .47 |
| 2 | Medium green | .53 / .53 | .53 / .07 / .20 |
| 3 | Light green | .67 / .40 | .67 / .17 / .27 |
| 4 | Dark blue | .40 / .60 | .40 / .40 / 1.00 |
| 5 | Light blue | .53 / .53 | .53 / .43 / .93 |
| 6 | Dark red | .47 / .47 | .47 / .83 / .30 |
| 7 | Cyan | .67 / .60 | .73 / 0 / .70 |
| 8 | Medium red | .53 / .60 | .53 / .93 / .27 |
| 9 | Light red | .67 / .60 | .67 / .93 / .27 |
| A | Dark yellow | .73 / .47 | .73 / .57 / .07 |
| B | Light yellow | .80 / .33 | .80 / .57 / .17 |
| C | Dark green | .46 / .47 | .47 / .13 / .23 |
| D | Magenta | .53 / .40 | .53 / .73 / .67 |
| E | Grey | .80 / 0 | .80 / .47 / .47 |
| F | White | 1 / 0 | 1 / .47 / .47 |

Rich Drushel’s R80 ADAM/TMS9928A colour-bar framegrab found modal RGB (207,79,15) for index 8 and (191,207,175) for F. These are measured after that machine’s encoder and capture path. Use the indices as the digital oracle and record the board, connector and capture chain for analog comparisons. [ADAM measurements] p. 162 (`hw-measured` on the named ADAM, [U-0527] for SG output calibration).

## Differences from Sega VDP compatibility modes

| Feature | Discrete TI | SMS / GG with M4 clear | Evidence |
|---|---|---|---|
| Picture generator | Four standard modes above, per-sprite early clock. | Shares basic name/pattern and sprite formats. R0.D3 can add a global eight-pixel sprite shift. | [TI] §§2.2–4 (`official`), [SMS legacy] (`single-source` for shift). |
| Colour | Fifteen analog colours plus transparent. No CRAM. | SMS substitutes fixed SMS RGB codes. GG reportedly takes indices from programmable CRAM $10–1F. | [TI] table 2-3 (`official`), [SMS legacy] (`consensus` SMS, `single-source` GG). |
| Command and registers | D7 selects a register, only R0–7. R1.D7 changes physical DRAM addressing. | Command 11 targets CRAM, command 10 uses a four-bit register index. Sega adds mode control, scroll registers and line-counter reload. | [SC notes] §6 (`hw-measured` on 9929A), [SMS ports] and register table (`official` for documented commands). |
| Interrupts and counters | Frame pending gates /INT. No line-counter interrupt or CPU H/V counter ports. | Line and frame requests share IRQ. $7E reads V and $7F reads latched H on SMS. | [TI] §§2.1–3 (`official`), [SMS ports] “Interrupts”, “Counters” (`official`/ `single-source` per target). |
| Overflow and collision | D6 qualifies a five-bit index. Transparent colour can collide. | Four-sprite legacy capacity is retained. The low five bits and offscreen/transparent coincidence require Sega-specific evidence. | [TI] §2.3 (`official`), [SMS legacy] and [U-0406](../../unknowns/U-0406-sms-vdp-status-low-bits.md) (`unknown` for Sega edge cases). |
| Access timing | Use TI mode-specific windows above. | Sega counter/slot and VRAM/CRAM access rules vary by ASIC and mode. Mode 4 timings cannot establish TI legacy access slots. | [TI] table 2-2 (`official`), [SMS ports] “VRAM access” (individual source grades there). |

## Test expectations

All SG/SC expectations in this table are `single-source`. Manual citations identify the basis for each probe.

| Stimulus | Observable and confidence |
|---|---|
| Public [240p Test Suite, SG build](https://github.com/nanochess/240pTestSuite_colecovision) | Use the SG cartridge build for geometry, colour bars and motion patterns. The project README illustrates MSX runs. Expected SG output is `single-source` unless matched to a named SG capture. |
| Public [Mode 3 test](https://www.smspower.org/forums/14551-CallForTestTms9918Mode3OnGgSmsSg) | Inspect 4×4 block order and row selection. Author expectations are `single-source` without a matching board capture. |
| Public [TMS9918 Color Test Program](https://www.smspower.org/forums/8224-TMS9918ColorsForSMSVDP) | Compare legacy index ordering across implementations. SMS/GG results in that thread apply to the stated console. No discrete SG electrical-level golden found there. `single-source` for an SG expectation. |
| Public VATT, MSX build | Transfer-spacing sweep on related silicon. Published MSX measurements include successful 27-T-state spacing on tested machines. This is cross-platform timing evidence, not an SG cartridge. [VATT], [MSX results] (`single-source` for use on SG). |
| Synthetic sprite/status probe | Place five records on one line, transparent first sprite overlapping a second set pixel, then terminate the list. With F cleared expect C=1, 5S=1, index 4. Read twice outside evaluation and verify D7:5 clear on the second read. Repeat with the fifth sprite alone overlapping another to test exclusion. [TI] §2.3 (`single-source` expectation). |
| Synthetic port/raster probe | Read two known bytes straddling $3FFF with safe spacing, interrupt a control pair with a status read, compare fast writes during display-off and Graphics II. Count 342 dots and 262/313 lines per frame. Use [U-0525] for overspeed values. [TI] §§2.1, 3.6 and [Young] §2.3 (`single-source` expectation). |

[TI]: https://peacockmedia.software/tms/TMS9918datasheet.pdf
[SC service]: https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf
[Young]: https://github.com/cbmeeks/TMS9918/blob/master/tms9918a.txt
[SC notes]: https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt
[VDP model]: https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/video/tms9928a.cpp
[ADAM measurements]: https://www.colecoadam.net/newsletters/This%20Week%20with%20My%20Coleco%20ADAM%20-%20Collection%20by%20Rich%20Drushel%20%28incomplete%29.pdf#page=162
[Timing reconstruction]: https://map.grauw.nl/articles/vdp-vram-timing/vdp-timing-2.html
[VATT]: https://www.msx.org/forum/msx-talk/development/vatt-vram-access-timing-tester?page=12
[MSX results]: https://aoineko.org/msxgl/index.php?title=VRAM_access_timing
[SMS legacy]: ../sms/vdp.md#legacy-graphics-m4-clear
[SMS ports]: ../sms/vdp.md
[U-0525]: ../../unknowns/U-0525-sg-vdp-access-phase.md
[U-0526]: ../../unknowns/U-0526-sg-vdp-address-masks.md
[U-0527]: ../../unknowns/U-0527-sg-palette-capture.md

## I-SG1b presentation and phase conventions

The nominal RGB v1 presentation tables use TI table 2-3 as their input.
Subtract 0.47 from each component difference level, then add the resulting
differences to Y for R and B. Solve Y = 0.299 R + 0.587 G + 0.114 B for G.
For composite v1, take Y from the 9918A column and use the component
difference levels as an approximation of decoded chroma. Index zero is mapped
to black if it reaches presentation. Clamp each channel to [0, 1] and round
to the nearest 8-bit value. There is no additional gamma or capture-chain
correction. The coefficients and approximation are presentation policy.
Actual SG/SC output calibration remains unknown ([U-0527]). The selected DAC
profile and the line source determine the table, independently of pixel tags.

The HACK-0016 transfer model uses the 2 µs disabled-display budget for
unsupported mixed modes, which display the backdrop in this model. It
samples R1.D7 at service completion when the modeled DRAM access occurs.
The pin mapping specifies the permutation. Evidence for which setting an
in-flight transfer uses when R1.D7 changes between the CPU strobe and
service is unknown ([U-0525]).

TI §2.3.2 includes partially and wholly offscreen sprites in coincidence
(`official`). Therefore the provisional per-dot model continues testing
coincidence to the right of graphics x=255, including dots beyond the
captured right border. The latch timing remains under HACK-0016 ([U-0525]).
