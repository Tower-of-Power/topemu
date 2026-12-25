<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo Virtual Boy: hardware research (slug `vb`)

- **Date:** 2026-12-23
- **Status:** research note for a new family. The plan is in [plan.md](plan.md), and colour in the presentation in [colour.md](colour.md).
- **Superseded for sections 2.3 to 2.5 (2026-12-24):** the board, video and sound sections of [1] have since been read in full, and the pinned reference was read for what [1] leaves open. The module headers of `top-vb`, `top-vip` and `top-vsu` are the specification; a `doc-recalled` label below no longer marks an open re-read.
- **Unknown range:** U-4120..U-4179.
- **Policy:** [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). The first version of this note was written from documentation only. No vendor source or firmware disassembly was opened. Numbers in square brackets refer to [References](#references).

## Confidence labels used here

| Label | Meaning |
|---|---|
| `doc-verified` | Read in [1] during this research session. |
| `doc-recalled` | Stated from the author's knowledge of [1] and [2]; the page was not re-read in this session. The spec ticket of the component must re-read the section before code depends on the number. |
| `official` | NEC's processor manual [3]. |
| `open` | Not settled by documentation; an unknown is filed or proposed. |

## 1. Summary

The Virtual Boy (model VUE-001, 1995, Japan and North America) is a table-top
console with a fixed stereoscopic display. It has one processor, one video
chip, one sound chip, a 16-bit timer, one controller port and an unused link
port. Cartridges hold ROM and optionally battery RAM, with no mapper. The
console has **no firmware**: the processor starts in the cartridge ROM.
(`doc-verified` \[1].)

The library is 22 retail titles (`doc-recalled`), all cartridge, none with
special hardware in the cartridge. The machine is small. Its two unusual
properties are the display, which produces one picture per eye from a
vibrating mirror and a column of 224 red LEDs, and the variable cost of the
video chip's drawing pass.

## 2. Hardware inventory

### 2.1 Processor

| Item | Value | Confidence |
|---|---|---|
| Part | "NVC", a Nintendo-marked NEC V810 with added instructions | `doc-verified` \[1] |
| Clock | 20.0 MHz | `doc-verified` \[1] |
| Data bus | 16 bits; a word access is two beats | `doc-verified` \[1] |
| Address bus | 27 bits; address bits 31..27 are ignored | `doc-verified` \[1] |
| Reset entry | handler at `0xFFFF_FFF0` | `doc-verified` \[1] |
| PIR (system register 6) | `0x0000_5346` | `doc-verified` \[1] |
| Instruction cache | 1 KiB, as the stock part | `doc-verified` \[1] |

Added instructions, absent from the stock V810 (`doc-verified` \[1]):

| Instruction | Encoding | Clocks | Effect (summary) |
|---|---|---:|---|
| CLI | primary opcode `010110` (format II) | 12 | clear PSW.ID |
| SEI | primary opcode `011110` (format II) | 12 | set PSW.ID |
| XB | format VII, subcode `001000` | 6 | swap the two low bytes of a register |
| XH | format VII, subcode `001001` | 1 | swap the two halfwords of a register |
| REV | format VII, subcode `001010` | 22 | reverse the 32 bits |
| MPYHW | format VII, subcode `001100` | 9 | signed multiply by the low 17 bits of the source |

The bit-string group and the single-precision floating-point group exist as
on the stock part and retail software uses both (`doc-verified` \[1] for
presence; use by retail software `doc-recalled`).

Interrupts and exceptions (`doc-verified` \[1]):

| Source | Level | Code | Handler |
|---|---:|---|---|
| Game pad | 0 | `0xFE00` | `0xFFFF_FE00` |
| Timer zero | 1 | `0xFE10` | `0xFFFF_FE10` |
| Game pak | 2 | `0xFE20` | `0xFFFF_FE20` |
| Communication | 3 | `0xFE30` | `0xFFFF_FE30` |
| VIP | 4 | `0xFE40` | `0xFFFF_FE40` |
| Floating point | — | — | `0xFFFF_FF60` |
| Zero division | — | — | `0xFFFF_FF80` |
| Illegal opcode | — | `0xFF90` | `0xFFFF_FF90` |
| TRAP, vector below 16 | — | — | `0xFFFF_FFA0` |
| TRAP, vector 16 and above | — | — | `0xFFFF_FFB0` |
| Address trap | — | — | `0xFFFF_FFC0` |
| Duplexed exception | — | — | `0xFFFF_FFD0` |
| Reset | — | `0xFFF0` | `0xFFFF_FFF0` |

Open points on the processor: the cycle counts of loads, stores and I/O on
this bus, of floating-point operand cases, of bit-string operations and of a
taken branch to the next instruction are flagged as needing research in \[1]
(`open`, U-4121). What system registers 29 to 31 are for is not documented
(`open`, U-4122).

### 2.2 Memory map

All `doc-verified` \[1]. The region is selected by address bits 26..24.

| Range | Region | Notes |
|---|---|---|
| `0x0000_0000–0x00FF_FFFF` | VIP (video) | map repeats every `0x8_0000` |
| `0x0100_0000–0x01FF_FFFF` | VSU (sound) | |
| `0x0200_0000–0x02FF_FFFF` | Miscellaneous hardware | block of `0x40` bytes repeats |
| `0x0300_0000–0x03FF_FFFF` | Unmapped | reads zero, writes ignored |
| `0x0400_0000–0x04FF_FFFF` | Game pak expansion | unused by retail paks |
| `0x0500_0000–0x05FF_FFFF` | Work RAM, 64 KiB | address bits 23..16 ignored |
| `0x0600_0000–0x06FF_FFFF` | Game pak RAM | size is a power of two and repeats |
| `0x0700_0000–0x07FF_FFFF` | Game pak ROM | size is a power of two and repeats |

Work RAM is documented as needing 200 µs after power-on and eight dummy
reads before use (`doc-verified` \[1]); the contents at power-on are `open`
(U-4123).

### 2.3 Miscellaneous hardware (`0x0200_0000`)

Registers are 8 bits wide, four bytes apart, and accept any access width
(`doc-verified` \[1] for names and addresses; bit layouts `doc-recalled`,
consistent with the summary read in this session).

| Address | Name | Function |
|---|---|---|
| `+0x00` | CCR | link control: 7 C-Int-Inh, 4 C-Clk-Sel, 2 C-Start, 1 C-Stat |
| `+0x04` | CCSR | link auxiliary (COMCNT) control: 7 CC-Int-Inh, 4 CC-Int-Lev, 3 CC-Sig, 2 CC-Smp, 1 CC-Wr, 0 CC-Rd |
| `+0x08` | CDTR | link transmit data |
| `+0x0C` | CDRR | link receive data |
| `+0x10` | SDLR | game pad data, low byte |
| `+0x14` | SDHR | game pad data, high byte |
| `+0x18` | TLR | timer counter and reload, low byte |
| `+0x1C` | THR | timer counter and reload, high byte |
| `+0x20` | TCR | timer control: 4 T-Clk-Sel, 3 Tim-Z-Int, 2 Z-Stat-Clr, 1 Z-Stat, 0 T-Enb |
| `+0x24` | WCR | wait control: 1 EXP1W, 0 ROM1W (set = one wait, clear = two) |
| `+0x28` | SCR | game pad control: 7 K-Int-Inh, 5 Para/Si, 4 Soft-Ck, 2 HW-Si, 1 Si-Stat, 0 S-Abt-Dis |

**Timer.** A 16-bit down counter with a reload value. T-Clk-Sel selects a
100 µs or a 20 µs period: 2,000 or 400 processor clocks. An internal tick
counter runs every 20 µs, modulo 5, even when the timer is disabled, and the
100 µs period is five ticks. The zero status and its interrupt are raised
when the counter goes from non-zero to zero, not when zero is loaded.
Z-Stat-Clr clears the status and acknowledges the interrupt. Switching
T-Clk-Sel from 0 to 1 at a non-zero tick count decrements the counter once.
(`doc-recalled` \[1].) The initial tick phase and the exact clear rules while
the counter is zero are `open` (U-4124).

**Game pad.** One port, 16 bits shifted in serially. A hardware read is
started by HW-Si and takes 512 µs (16 bits at 31.25 kHz); Si-Stat is set while
it runs and S-Abt-Dis cancels it. A software read toggles Soft-Ck. Bit order
from bit 15 down: right pad Down, right pad Left, Select, Start, left pad Up,
Down, Left, Right, right pad Right, right pad Up, L, R, B, A, a signature bit
that always reads 1, and the low-battery flag. Because the signature bit is
always set, the key-input interrupt is effectively never used by retail
software. (`doc-recalled` \[1].) The number of Soft-Ck writes a software read
needs is disputed in \[1] (`open`, U-4125).

**Link port.** Eight bits per exchange at 50 kHz, 160 µs in total, with an
internal or external clock and a completion interrupt (`doc-recalled` \[1]).
The cable was never sold and no retail title uses the port.

### 2.4 VIP (video)

Memory map (`doc-verified` \[1]):

| Range | Content |
|---|---|
| `0x0_0000–0x0_5FFF` | Left frame buffer 0 |
| `0x0_6000–0x0_7FFF` | Character table 0 |
| `0x0_8000–0x0_DFFF` | Left frame buffer 1 |
| `0x0_E000–0x0_FFFF` | Character table 1 |
| `0x1_0000–0x1_5FFF` | Right frame buffer 0 |
| `0x1_6000–0x1_7FFF` | Character table 2 |
| `0x1_8000–0x1_DFFF` | Right frame buffer 1 |
| `0x1_E000–0x1_FFFF` | Character table 3 |
| `0x2_0000–0x3_D7FF` | Background maps and world parameters |
| `0x3_D800–0x3_DBFF` | World attributes (32 worlds of 16 halfwords) |
| `0x3_DC00–0x3_DDFF` | Left column table (256 halfwords) |
| `0x3_DE00–0x3_DFFF` | Right column table (256 halfwords) |
| `0x3_E000–0x3_FFFF` | Object attributes (1,024 objects of 4 halfwords) |
| `0x4_0000–0x5_DFFF` | Unmapped |
| `0x5_E000–0x5_FFFF` | Registers (decoded from `0x5_F800`) |
| `0x6_0000–0x7_7FFF` | Unmapped |
| `0x7_8000–0x7_FFFF` | The four character tables again, contiguous |

Registers, 16 bits, addresses `doc-verified` \[1], bit layouts `doc-recalled`:

| Address | Name | Content |
|---|---|---|
| `0x5_F800` | INTPND | pending: 15 TIMEERR, 14 XPEND, 13 SBHIT, 4 FRAMESTART, 3 GAMESTART, 2 RFBEND, 1 LFBEND, 0 SCANERR |
| `0x5_F802` | INTENB | enable, same bits |
| `0x5_F804` | INTCLR | write 1 to clear, same bits |
| `0x5_F820` | DPSTTS | read: 10 LOCK, 9 SYNCE, 8 RE, 7 FCLK, 6 SCANRDY, 5 R1BSY, 4 L1BSY, 3 R0BSY, 2 L0BSY, 1 DISP |
| `0x5_F822` | DPCTRL | write: 10 LOCK, 9 SYNCE, 8 RE, 1 DISP, 0 DPRST |
| `0x5_F824–828` | BRTA, BRTB, BRTC | brightness durations |
| `0x5_F82A` | REST | idle duration after the three pulses |
| `0x5_F82E` | FRMCYC | bits 3..0: display frames per game frame, minus one |
| `0x5_F830` | CTA | column table read positions, one byte per eye |
| `0x5_F840` | XPSTTS | read: 15 SBOUT, 12..8 SBCOUNT, 4 OVERTIME, 3 F1BSY, 2 F0BSY, 1 XPEN |
| `0x5_F842` | XPCTRL | write: 12..8 SBCMP, 1 XPEN, 0 XPRST |
| `0x5_F844` | VER | reads 2 |
| `0x5_F848–84E` | SPT0–SPT3 | last object index of each of the four object groups |
| `0x5_F860–866` | GPLT0–GPLT3 | background palettes |
| `0x5_F868–86E` | JPLT0–JPLT3 | object palettes |
| `0x5_F870` | BKCOL | backdrop level, bits 1..0 |

**Picture.** 384 columns by 224 rows per eye, 2 bits per pixel. A frame
buffer stores 384 columns of 256 rows (64 bytes per column, 24,576 bytes),
column-major; 32 rows of each column are never shown. Each eye has two frame
buffers and the chip alternates: it draws into one pair while the other pair
is displayed. (`doc-recalled` \[1].)

**Display timing.** One display frame is 20 ms nominal (50 Hz), which is
400,000 processor clocks. FCLK rises at 0 ms. The left frame buffer is shown
from 3 ms to 8 ms, FCLK falls at 10 ms, and the right frame buffer is shown
from 13 ms to 18 ms. (`doc-recalled` \[1].) The mirror is a mechanical
resonator, so the true frame rate depends on the unit; figures near 50.2 Hz
are quoted in emulator documentation. The exact period that the reference
emulator uses, and whether the period should be a board constant, is `open`
(U-4120).

**Brightness.** The display has four levels per pixel. Level 0 is dark. For
levels 1, 2 and 3 the LED is lit for BRTA, BRTB and BRTA+BRTB+BRTC units
within each column time, and pulses that do not fit are cut. The column table gives, for groups of columns, the
column duration (low byte, plus one, in 200 ns units) and a repeat count
(high byte, plus one) that multiplies the lit time. The result is a
continuous brightness per pixel, not four fixed shades. The brightness
registers count units of 5 ns (`doc-verified` \[1], with the column table
entry format and the cut). How the lit time maps to a perceived shade is
`open` (U-4126).

**Drawing.** When drawing is enabled the chip fills the idle frame-buffer
pair once per game frame (FRMCYC+1 display frames). It works in 28 blocks of
8 rows; SBCOUNT is the current block, SBOUT pulses per block and SBHIT fires
when SBCOUNT equals SBCMP. XPEND marks the end. An empty frame takes about
2.8 ms; the real time depends on what is drawn, and OVERTIME / TIMEERR report
a pass that did not finish in time. (`doc-recalled` \[1].) The cost model per
world type is `open` (U-4127), as is the SBOUT pulse length (56 µs in the
manufacturer's text against up to 120 µs measured, U-4128) and the frame
buffer selected first after reset (U-4129).

**Worlds.** 32 worlds, processed from 31 down to 0, each 16 halfwords: a
control word (LON, RON, 2-bit mode BGM, SCX, SCY, OVER, END, 4-bit map base)
followed by GX, GP, GY, MX, MP, MY, W, H, the parameter base, the overplane
character, and five unused halfwords. Modes: normal background, background
with a per-row horizontal offset table (H-bias), affine background with a
per-row parameter table, and object group. A world is drawn to the left
buffer when LON is set and to the right when RON is set; GP and MP shift the
two eyes in opposite directions (parallax). END stops processing.
(`doc-recalled` \[1].) Unusual sizes and parallax values need research in
\[1] (`open`, U-4130).

**Backgrounds, characters, objects.** A background map is 64×64 cells of one
halfword (palette 15..14, horizontal flip 13, vertical flip 12, character
10..0), 8,192 bytes. There are 2,048 characters of 8×8 pixels at 2 bits per
pixel, 16 bytes each. There are 1,024 objects of four halfwords: JX; JLON,
JRON and a signed parallax JP; JY; palette, flips and character. Objects are
drawn in up to four groups selected by SPT3..SPT0, one group per object-mode
world. Palette registers map pixel values 1..3 to levels through bit pairs
3..2, 5..4 and 7..6; value 0 is transparent. (`doc-recalled` \[1].)

### 2.5 VSU (sound)

Six channels: channels 1 to 4 play a 32-step wave, channel 5 plays a wave
with frequency sweep or modulation, channel 6 is noise. Each has an enable
and auto-stop interval register, left and right levels (4 bits each), an
11-bit frequency, and an envelope with initial level, direction, step
interval and repeat. (`doc-verified` \[1] for the channel blocks; details
`doc-recalled`.)

| Address | Content |
|---|---|
| `0x0100_0000 + 0x80·n` (n = 0..4) | wave table n: 32 samples of 6 bits, four bytes apart |
| `0x0100_0280` | modulation table: 32 signed 8-bit values, four bytes apart |
| `0x0100_0400 + 0x40·c` (c = 0..5) | channel c: `+0x00` INT, `+0x04` LRV, `+0x08` FQL, `+0x0C` FQH, `+0x10` EV0, `+0x14` EV1, `+0x18` RAM (wave select; noise tap on channel 6), `+0x1C` SWP (channel 5) |
| `0x0100_0580` | SSTOP: bit 0 stops all channels |

Clocks: the base clock is 5 MHz (processor clock ÷ 4). A wave channel
advances one sample every `2048 − F` periods of 5 MHz; the noise channel
shifts every `2048 − F` periods of 500 kHz (`doc-verified` \[1]). The
documentation gives the output rate as 41,700 Hz; 5 MHz ÷ 120 =
41,666.67 Hz is the derivation assumed here (`doc-recalled`). Each side is
10 bits: level times envelope keeps its highest 5 bits plus one when
neither is zero, times the 6-bit sample, summed over the channels, highest
10 of 14 bits, at most 685 (`doc-verified`). A write to the interval
register restarts the channel's counters and clears the noise register
(`doc-verified`). The interval unit is about 3.84 ms, the envelope unit about
15.36 ms, and the sweep/modulation unit about 0.96 ms or 7.68 ms. Wave tables
can be written only while every channel is stopped. All registers are
write-only. The noise generator is a 15-bit shift register with eight
selectable feedback taps. Exact divider chains as integers of the 5 MHz
clock, the tap table, and the phase reset rules are `open` until re-read
(U-4131); the analogue output stage (filter, level) is `open` (U-4132).

### 2.6 Clock tree

| Clock | Exact value | Derivation |
|---|---|---|
| Processor | 20,000,000 Hz | crystal (`doc-verified` \[1] gives 20.0 MHz; tolerance not documented) |
| VSU | 5,000,000 Hz | processor ÷ 4 |
| VSU output | 125,000/3 Hz | VSU ÷ 120 |
| Noise base | 500,000 Hz | VSU ÷ 10 |
| Timer tick | 50,000 Hz | processor ÷ 400 |
| Game pad shift | 31,250 Hz | processor ÷ 640 |
| Link bit | 50,000 Hz | processor ÷ 400 |
| Display frame | 50 Hz nominal | 400,000 processor clocks (U-4120) |
| Column length unit | 5,000,000 Hz | 200 ns = 4 processor clocks |

A project time base of 20,000,000 ticks per second represents every clock
above as an integer number of ticks.

### 2.7 Media, models, regions

- Cartridge ("game pak"): ROM from 512 KiB to 2 MiB in retail paks (the map
  allows 16 MiB), optional 8 KiB battery RAM in a few titles, no mapper and
  no copy protection (`doc-recalled`). The header is the 32 bytes at
  `0x07FF_FDE0`: title (20 bytes, Shift JIS), 5 reserved bytes, maker code
  (2), game code (4), version (1) (`doc-verified` \[1]).
- One model. Japan and North America releases; no region lock and no
  television standard, because the display is built in (`doc-recalled`).
- Firmware: none. Nothing to dump, nothing to replace.
- Peripherals: the controller is the only one sold. The link cable exists
  only as hobbyist hardware.

## 3. What TopEmu already has

| Need | Existing crate | What changes |
|---|---|---|
| V810 core | `top-v810` (PC-FX profile) | A second profile: PIR `0x5346`, the six added instructions (today the crate's header lists them as illegal on the PC-FX profile), 20 MHz, a 16-bit data bus everywhere, no I/O space devices. Bit strings, floating point and the instruction cache are already there. |
| State codec | `top-state` | none |
| Time base | `top-time` | a new domain id, assigned at integration |
| Picture and sound transport | `top-bus::av` (`FrameSink`, `PixelCode`, `SourceId`) | a new source id; see the stereo question in the plan |
| Cartridge identification | `top-cart` | a small `vb` module: header, power-of-two sizes, battery RAM |
| Audio resampling | `top-audio` | none expected: 125,000/3 Hz to 48 kHz |
| Session, desktop, debugger | `top-session`, `top-host-api`, `top-ui` | family registration; stereo presentation modes |

New: the VIP, the VSU, the board (decode, timer, game pad, link port, wait
control) and the machine assembly.

## 4. Test software

| Suite | What it covers | Licence | Confidence |
|---|---|---|---|
| Hobbyist hardware tests published on the Planet Virtual Boy site and forum | VIP timing, timer, game pad | varies per author, to be checked per file before use | `open` |
| Own tests assembled with a V810 assembler | everything we specify | ours | — |

No community suite comparable to the well-known 8-bit ones was identified
from documentation alone. The plan treats test coverage as own work plus the
reference emulator as oracle.

## 5. Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for |
|---|---|---|
| Mednafen, `vb` module | GPL-2.0-or-later | Whole system; already the project's V810 reference for the PC-FX, which keeps one processor lineage. **Proposed reference.** |
| MAME, `vboy` driver | BSD-3-Clause (driver), GPL for the whole | Second voice on the VIP and timer |
| Red Viper / Reality Boy lineage | GPL-style, to confirm | Compatibility notes; uses a dynamic recompiler, not a timing reference |
| The emulator by the author of \[1] | to confirm | Agrees with \[1] by construction; one voice with it |

## 6. Open questions

1. Frame period and whether it is a constant (U-4120).
2. The drawing cost model (U-4127): software polls XPSTTS and relies on
   OVERTIME behaviour; the reference emulator's model becomes the contract.
3. How the canonical picture carries two eyes (plan D3, KERNEL-GAP).
4. Brightness to light: unit, saturation, and the default red (U-4126).
5. VSU divider chains and noise taps, to re-read (U-4131), and the output
   stage (U-4132).
6. V810 bus cycle counts on this board (U-4121).

## References

1. Guy Perfect, *Virtual Boy Sacred Tech Scroll* (hardware documentation),
   Planet Virtual Boy. <https://www.virtual-boy.com/documents/virtual-boy-sacred-tech-scroll/>.
   Sections "CPU", "Memory map", "Hardware components", "VIP", "VSU",
   "Game Pak". Read on 2026-12-23.
2. Nintendo, *Virtual Boy Development Manual* (developer documentation),
   as summarised and corrected by \[1]. Not read directly in this session.
3. NEC, *V810 Family 32-bit Microprocessor User's Manual: Architecture*
   (the document `top-v810` already cites).
4. Mednafen documentation, Virtual Boy module page (settings and
   presentation modes). <https://mednafen.github.io/documentation/vb.html>.
   Not re-read in this session.
