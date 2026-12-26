<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega System 32 and Multi 32 hardware research

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `system32`
- Board hardware: `crates/top-arcade-system32`
- Unknown range: U-5720..U-5759
- Scope: System 32, direct pairs of System 32 boards and the two-output Multi 32.
- Recommendation: start with *Spider-Man* and *Holosseum*. The former exercises
  both graphics buses and four players. The latter runs without populated background
  graphics. See the [implementation plan](plan.md).

## Library and hardware boundary

**Product decision.** Use one **Arcade** entry under [ADR-0075](../../adr/0075-arcade-family.md).
Select the processor, bus, ROM layout, sound circuit, expansion, cabinet and
security devices from the verified set revision. Screen count alone cannot identify
the machine. *F1 Exhaust Note* connects two System 32 boards. *OutRunners* drives
both monitors from one Multi 32 [D 3578–3588, 5694–5708, 2547–2624, 6010].

## Confidence and scope of evidence

Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md), **Documented** denotes
`single-source` unless qualified as official. **Cross-checked** identifies a specific
comparison and counts as consensus only with independent evidence. **Verified on hardware**
requires a cited measurement on a named board. **Unknown** refers to §10. Labels
and citations cover the following paragraph or table, including arithmetic on the
given clocks. Addresses, byte offsets and masks are hexadecimal. Sizes, bit numbers,
counts and frequencies are decimal unless prefixed with `0x`. Ranges include both ends.

[D] and [V] give the baseline maps and media. Prefer the newer [D2], [V2] and
[C2] where they differ. They are the same project and count as one voice.
PCB descriptions and reports of particular scenes are attributed observations.
No board, game or reference emulator was run for this note. None of the proposed
tests or profiles has hardware verification here.

## 1. Board revisions and clocks

**Documented** [D 19–88, 91–116, 164–230, 330–341, 401–414, 2233–2294,
2547–2624], [C 35–74, 85–105], [R 57–68, 84], [M 4–7, 178–181], [P 316–343].

| Domain | System 32, e.g. 837-7428 | Multi 32, e.g. 837-8676 |
|---|---|---|
| Main CPU | NEC V60 µPD70616, 32,215,900 / 2 = 16,107,950 Hz | NEC V70 µPD70632, 40 MHz / 2 = 20 MHz |
| External data / address | 16 / 24 bits | 32 / 32 bits, board decodes low 24 |
| Z80, each 315-5296 and each YM3438 | 32,215,900 / 4 = 8,053,975 Hz | 32 MHz / 4 = 8 MHz |
| Sound sources | Two YM3438s and an eight-voice RAM player, 50 MHz / 4 = 12.5 MHz for PCM | One YM3438 and a 28-voice 315-5560, 40 MHz / 4 = 10 MHz for PCM |
| Native PCM frames/s | 12,500,000 / 384 ≈ 32,552.08 | 10,000,000 / 224 ≈ 44,642.86 |
| Cabinet | JAMMA, extra inputs on a daughterboard, second speaker connector | Two JAMMA edges, two I/O chips, separate palette and mixer per output |

**Documented** [D 30–63, 193–230, 333–336, 404–407, 2288–2291],
[L 193, 464–496, 1714, 1751–1755]. The System 32 PCM markings include ASSP
5C105 and 315-5476A. The RF5C68 interface is provisional for both (U-5740).
The Model 1 survey identifies a µPD70615 V60 at 16 MHz and two 315-5560s
on a 68000 sound board. Share CPU and PCM silicon work. Keep oscillator ratios,
CPU package, host bus, bank logic, routing and instance count in the machine profile.

## 2. Raster, reset and interrupts

**Documented** [D 782–798, 2270–2274, 2553–2555, 2596–2606],
[V 286, 345–350, 2184–2205, 2364–2401], [V2 33–41, 271, 2290–2298, 2469–2477].
Model 262 lines at 60 frames/s, active y = 0..223, blank from 224 to the next
line zero. This yields 15,720 lines/s and 38 blank lines. D15 of 31FF00
selects 320 or 416 visible pixels, starting at x = 0. Power-on in the reference
selects 416. The earlier comment giving 412 [V 61] disagrees with both renderers.
The configured 416-wide raster supplies no measured horizontal blanking or dot
clock. Only screen A requests blank interrupts on Multi 32. See U-5721 and U-5750.

**Documented** [C 85–105, 437–481, 539–550], [C2 346, 544–555, 564–591, 614–630],
[D 1144–1189]. These CPUs have 32-bit registers and little-endian memory.
Reset starts execution at FFFFFFF0, hence board FFFFF0, program offset 0FFFF0.
The reference starts PSW at 10000000 and SBR at zero. With PSW bit 18 set,
an accepted IRQ obtains vector byte v from the controller, saves old PSW then PC
on the descending interrupt stack and loads PC from the longword at
`(SBR aligned down to 4 KiB) + 4 × (0x40 + v)`. The reference's average
eight clocks per instruction is insufficient evidence for bus timing (U-5721).

### Main interrupt controller

**Documented** [D2 632–639, 663–812, 2262–2265, 2563–2566], [C2 579–590].
Use byte offsets at D00000. Control bytes reset to FF with the line low.
Requests accumulate while masked. Clear stale requests before unmasking.

| Offset | Write effect |
|---|---|
| 00..04 | Vector bytes for blank start, blank end, sound reply, timer 0 and timer 1 in that order |
| 05 | Stored, purpose unknown |
| 06 | Mask by source, one inhibits |
| 07 | Pending bits, write zero to clear each selected source, one preserves it |
| 08..09 | Timer 0, low byte then low nibble of high byte |
| 0A..0B | Timer 1, same format |
| 0C..0F | Any write signals the sound controller, independent of data |

The lowest numbered unmasked pending source supplies its programmed byte at
acknowledge. CPU acceptance leaves the pending bit set. In contrast, [D 664–694,
718–744] used the first five bytes as source selectors and returned a slot number.
Distinguish these by programming vector 12 for blank start with no selector equal
to zero. [D2] predicts vector 12 and a fetch at SBR page offset 148. [D] predicts
no request after clearing pending bits. Silicon arbitration remains **Unknown** (U-5721).

Each timer byte write with a nonzero combined 12-bit count replaces that one-shot
deadline. Zero leaves an existing deadline alone in [D2 760–785]. Timer 0 counts
4,096 periods of the 32.2159 or 32 MHz oscillator per unit, including on V70.
Timer 1 counts 4,096 periods of 50 MHz, or 81.92 µs per unit. Reads throughout
return FF in [D2 714–731]. Countdown readback and partial reloads need a trace.

## 3. Main bus map

**Documented** [D 556–563, 864–889, 1064–1135, 1144–1189], [D2 1162–1208].
Clear the bits in the mirror column before comparing the range. A pair gives
System 32 / Multi 32. “Even” means one byte per 16-bit word, so a V70 longword
can reach two registers on lanes 0 and 2. Other RAM accepts individual byte
strobes. Unlisted regions and unused lanes read high in the baseline. Overlays
below supersede those defaults.

| Main address | Mirror | Access | Target |
|---|---|---|---|
| 000000..1FFFFF | — | R | Program and data ROM |
| 200000..20FFFF / 200000..21FFFF | 0F0000 / 0E0000 | R/W | Work RAM, 64 / 128 KiB |
| 300000..31FFFF | 0E0000 | R/W | 128 KiB video RAM including registers |
| 400000..41FFFF | 0E0000 | R/W | 128 KiB sprite RAM, lists, tables and pixels |
| 500000..50000F | 0FFFF0 | R/W even | Sprite controls |
| 600000..60FFFF | 0E0000 / 060000 | R/W | Palette A in two encodings |
| 610000..61007F | 0EFF80 / 06FF80 | R/W | Mixer A |
| 680000..68FFFF | 060000 | R/W | Multi 32 palette B |
| 690000..69007F | 06FF80 | R/W | Multi 32 mixer B |
| 700000..701FFF | 0FE000 | R/W | 8 KiB shared byte for byte with Z80 E000..FFFF |
| 800000..800FFF | — | R/W even | Communication board, 2 KiB shared |
| 801000, 801002 | — | R/W byte | Link enable and flags |
| C00000..C0001F | 0FFF80 / 07FF80 | R/W even | 315-5296 A |
| C80000..C8001F | 07FF80 | R/W even | Multi 32 I/O B |
| D00000..D0000F | 07FFF0 | R/W byte | Interrupts and timers |
| D80000..DFFFFF | — | R/W word | Changing read data, no established seed semantics |
| F00000..FFFFFF | — | R | Alias of program bytes 000000..0FFFFF |

**Unknown** (U-5720). [D 864–872] substitutes random values and discards writes.
This is no specification of a generator. Record accesses and keep diagnostic data
deterministic. No source establishes battery retention of the entire work RAM.

### Expansion decode

**Documented** [D 2305–2323, 2339–2367, 2379–2396, 2412–2430, 2441–2454,
2489–2495, 2640–2705, 5630–5653, 5679–5708, 5726–5737], [N 133–211].
The C0 expansion uses the A chip's mirror and even lanes. Fit only the declared
personality. Security overlays are in §5.

| Address | Device |
|---|---|
| C00040..C00057 | Three trackball counters in blocks of eight bytes |
| C00050..C00057 | Four-channel serial ADC on analog boards |
| C00060 | Multi 32 analog bank write, bit 0 |
| C00060..C00067 | 8255 A, B, C and control on four-player, fighter or Multi 32 six-player boards |
| C00040..C0005F and C00060..C0006F | CD variant only, SCSI controller and CXD1095 I/O |
| A00000..A00007 | *Air Rescue* master DSP interface, word accesses |
| 810000..810FFF | Direct pair only, 4 KiB shared words, initially all ones in the model |
| 818000..818003 | Direct pair role reads, zero on master and one on slave |

At 801000 bit 0 enables the link board, zero resets it. At 801002 bit 0
holds the host flag, writable while enabled, and bit 7 reads the inverted peer
flag. Other bits read high. *Rad Rally* and *OutRunners* configure different
link types [D 5846–5853, 5864–5871]. A direct pair has two CPU and sound
domains. Do not equate this RAM with the link board or with Multi 32's two
screens. Electrical timing, standalone variants and DSP signalling remain
**Unknown** (U-5751). CD and motion hardware are outside the first three gates.

## 4. I/O, persistence and controls

**Documented** [I 64–169], [D 808–855, 1294–1345, 1401–1429, 2246–2261,
2561–2586]. Offsets from C00000 or C80000 are bytes. A 315-5296 resets
to inputs and zero latches. An input read samples pins, an output read returns
its latch. Writing an input preloads the value driven on a later direction change.

| Offset | Port | Wiring |
|---|---|---|
| 00, 02 | A, B | P1, P2. Active low bits 0..2 actions, 4..7 down, up, right, left |
| 04 | C | No standard player assignment |
| 06 | D | Coin counters on bits 0, 1, set-specific outputs, System 32 serial pins |
| 08 | E | Active low service, test, coin 1, coin 2, start 1, start 2 on bits 0..5 |
| 0A | F | DIP 1..4 on bits 0..3, board service/test on 4, 5, serial DO active high on 7 |
| 0C, 0E | G, H | Cabinet outputs on G, external tile bank on H of first chip |
| 10..16 | ID | Read successive ASCII letters of SEGA |
| 18, 1C | Control | Both read back, write 1C. Bit 1 enables this display, first chip bit 2 high releases Z80 reset |
| 1A, 1E | Direction | Both read back, write 1E. One bit per port A..H, one means output |

On Multi 32 use each edge's service/test, coin on E2 and local start on E4,
subject to overrides below. The second chip's H replaces the first chip's D
for serial output. Both F7 inputs see the same EEPROM. Control bit 3 selects
a possible clock function for output 2. [I 137–148] describes divider fields
but supplies no board timing for this mode (U-5722).

**Documented** [D 44–63, 199, 330–337, 401–416, 2250–2261, 2581–2586,
3211–3212, 4556–4557, 4643–4644], [E 377–429, 623–667, 1100]. Drive CS,
clock and DI on bits 5, 6 and 7 respectively. The 93C46 model has 64 words
of 16 bits. With CS high, clock in a start one, two opcode bits and six
address bits MSB first on rising edges. Opcodes 1, 2 and 3 write, read and
erase a word. For opcode zero the high address pair selects write disable,
write all, erase all or write enable in ascending order. Drop CS to end a
transfer. Preserve busy/ready, write enable and incomplete serial transfers
in state. Store 128 bytes per cabinet, seeded once from a big-endian factory
region where supplied. *Alien 3*, *Dark Edge* and *Title Fight* surveys say
93C45. Part, write timing and other retained RAM need checking (U-5720).
EEPROM settings and security-module battery state have different lifetimes.

### Cabinet profiles

**Documented** [D 143–158, 396, 460–478, 1491–1621, 1638–1684, 1715–1754,
1910–2040, 2073–2152, 2160–2199, 2305–2396, 2640–2675, 5462–5493, 5522–5554],
[A 81–85, 101–111, 128–132], [T 95–106, 204–210, 338–352, 377–386].

- **Four players.** On 837-7968 the parallel interface supplies P3 and P4
  on A and B in normal player order. C0 and C1 start them. *Spider-Man* and
  *Arabian Fight* use two actions, *Golden Axe: The Revenge of Death Adder*
  three. For `spidmanu`, `arabfgtu` and `ga2u`, E2/E3 take coins 4/3
  and expansion C2/C3 coins 2/1.
- **Fighters.** *Burning Rival* assigns actions 4, 5, 6 to expansion B5, B4,
  B7 for P1 and B0, B1, B2 for P2. *Dark Edge* places actions 1 and 2 at
  player bits 1 and 2, then actions 3..5 in those same expansion positions.
- **SegaSonic.** P1..3 have independent µPD4701A counters at C00040,
  C00048 and C00050. Offsets 0/2 read X low/high, 4/6 Y low/high.
  Counts wrap at 12 bits, with switch status above the high nibble of count.
  Each access asserts select and may relatch. Any write in that block resets
  both axes of that player. Reverse X only. A0, B0 and A2 are the actions,
  E6 and E7 coin and start for P3.
- **Serial ADC.** A write to C00050 + twice the channel number loads one
  8-bit sample in the MSM6253 model. Read any channel eight times for D7
  first through D0 on bus bit 7. Other bus bits read high. Further shifts
  supply zero. Steering rests at 80 and pedals at zero in the input model.
- **Driving.** *Rad Mobile*, *Rad Rally* and each *F1 Exhaust Note* board
  use channels 0..2 for wheel, accelerator and brake. A1/A2 switch lights
  and wiper on `radm`. A0 toggles gear on `radr` with F3 high selecting manual.
  A0/A1 shift up/down on `f1en`. D2 drives the start lamp on `radm` and
  G0/G1 drive light/wiper lamps or entry/winner lamps on `radr`.
- **Alien 3: The Gun.** The mounted guns present P1 X/Y then P2 X/Y through
  the ADC. Treat them as absolute axes. No beam-hit time is supplied here.
  Each player has two active-low switches at bits 0 and 1. E2/E3 exchange
  coin inputs and E4 is service 2. D2/D3 drive recoil separately.
- **OutRunners.** ADC channels 0/1 always give left wheel and gas. Channels
  2/3 select left brake and right wheel with bank zero, right gas and brake
  with bank one. Each side has shift up/down on A0/A1, music controls on
  B0..2 and steering motor output on D4.
- **Stadium Cross.** Bank zero gives reversed steering and throttle for
  each side in turn. A0 and A2 are active-low attack and brake. A1 is
  active-high wheelie. **Title Fight** uses the high nibbles of A and B for
  left and right sticks on each side. E4/E5 start 1/2 on the first chip,
  3/4 on the second.

**Unknown** (U-5722, U-5750). Input defaults do not measure analog end stops,
sample latency, switch bounce, motor strength or seat-to-monitor phase.

## 5. Protection and board identity

**Documented** [D 9–14, 401–416, 1263–1268, 2412–2430, 2814–2824,
3175–3184, 3300–3322, 3411–3416, 3476–3481, 3896–3918, 4501–4508,
4603–4612, 4814–4826, 4854–4862, 4891–4901, 5741–5767, 5892–5910].
These are external device requirements. Handler ranges identify observations
to trace. They cannot establish that an entire range is a physical chip select.

| Set | Evidence and bus boundary |
|---|---|
| `spidman`, `radm`, `radr`, `alien3` | Listed as unprotected. Preserve their distinct I/O and settings. |
| `arabfgt`, `ga2` | Custom V25 daughterboards 834-8529-01 and -02 respectively, distinct encrypted instruction profiles. Reference CPU clock 10 MHz. |
| `brival` | FD1149 317-0212, observations at 20BA00..20BA07 on read and A00000..A00FFF on write |
| `darkedge` | FD1149 317-0204 with battery, A00000..A7FFFF accesses and blank-related activity |
| `sonic` | FD1149 317-0213, stage transition observed on writes at 20E5C4..20E5C5 |
| `sonicp` | Unprotected prototype with its own program. Retains the trackballs. |

For the V25 profile, the main side sees 2 KiB of dual-port RAM on even bytes
at A00000..A00FFF. The V25 maps the interface at 10000..1FFFF and its 64 KiB
program at 00000..0FFFF and F0000..FFFFF. Keep opcode fetches distinct from
data and identify the required device media separately from the V60 program.
This evidence does not establish a general V60 decryption stage. **Unknown**
(U-5723) covers the handshake, retention and timing. Require an authentic
device model before admitting protected profiles. No keys, transforms, patched
programs or simulated success responses form part of this contract.

## 6. Video RAM and layer generation

**Documented** [V 234–252, 531–535, 545–644, 693–805, 994–1040],
[V2 33–69, 141–153, 242–243, 530–555, 661–736, 793–885, 1023–1102,
1154–1191, 1211–1240, 1282–1321]. Word registers are at 31FF00 plus the
byte offsets below. Four scrolling planes share video RAM with text, bitmap,
line tables and registers. Writes can change graphics and names simultaneously.

| Offset | Function |
|---|---|
| 00 | Bits 0..3 flip each background, 8 inhibits its local Y flip, 9 globally flips both axes, 10 bank, 11 bitmap depth, 12/13 inhibit BG2/3, 14 independent Y zoom, 15 wide |
| 02 | Bits 0..5 disable BG0..3, text and bitmap. Bits 6..10 select outside for BG0..3 and bitmap, 11..15 enable their windows |
| 04 | Bits 0/1 X row scroll, 2/3 row select, 4/5 line windows for BG2/3 tables, 15..10 table base in 0800-byte units |
| 06 | One nibble per BG starting at the low end selects windows 0..3 by mask |
| 10 + 8n | X fraction, X integer, Y fraction, Y integer at successive words for BG n. Integers use 10 and 9 bits |
| 30 + 4n | X and Y destination centres for zoom planes. BG2/3 use the low nine X bits as an offset |
| 40 + 4n | Four page bytes, top left, top right, bottom left, bottom right. Use seven bits each |
| 50 + 4n | X and Y scales, low 12 bits, n = 0 or 1 |
| 5C | Text name page in bits 8..4 and character bank in 2..0 |
| 5E | Backdrop bank in bits 12..9, bit 15 enables low nine bits plus line modulo 512, otherwise low index zero |
| 60 + 8n | Five inclusive rectangles, left/top/right/bottom, X nine bits and Y eight. Bitmap uses rectangle 4 |
| 88, 8A, 8C | Bitmap X, Y and colour base |
| 8E | Bits 0..5 inhibit text, BG0..3 and bitmap. Bits 8..11 permit opaque zero on BG0..3 |

**Documented** [D2 2227–2247], [G 24–27, 297–313], [V 252, 784–802],
[V2 141–148, 530–541, 812–829, 936–945, 1095–1104]. Each BG covers
1,024 × 512 pixels. A page at video offset `page × 0x400` holds 32 × 16
row-major words. Bits 12..0 select a 16 × 16 tile, bits 12..4 also supply
the palette number, bits 14 and 15 flip X and Y. Append two high code bits.
On System 32 these are H0 above register 00 bit 10. Multi 32 takes successive
two-bit fields of the first H from BG0 upwards. A tile occupies 128 bytes.
In each eight-byte row take byte pairs of pixels, high nibble first, visiting
bytes 0, 2, 1, 3 within each four. Pen zero passes through unless **both**
name bit 13 and the plane's 8E opacity bit are set. Preserve coverage even
when the resulting index is zero. This revises [V 10–18, 702–704].

**Documented** [V2 793–801, 841–902, 1023–1082], [V 736–768].
For BG0/1 use the top eight X fraction bits and top seven Y fraction bits
in their original fractional positions. At a destination displacement d from
the centre, advance from scroll by d times the reciprocal scale. Unity is 0200,
minimum scale 0080, and the reference truncates the reciprocal to 20 fraction
bits. Use X scale for both axes unless 00 bit 14 selects separate Y.
The model sign-extends each centre from nine bits at unity, ten otherwise.
For BG2/3, add X scroll minus X offset to the column. Add Y scroll to the
row. Global and layer flips combine by XOR except that bit 8 suppresses
only the local Y contribution. Reverse the row lookup with the effective Y flip.

Within the selected table, byte offsets 000, 200, 400, 600 start 256-word
arrays for BG2 X, BG3 X, BG2 Y, BG3 Y. X adds ten bits, Y substitutes nine
bits for the row before adding Y scroll. With 04 bit 4 or 5, the corresponding
pair instead gives left/right limits for window 2 or 3. Index by globally
oriented line. Either endpoint FFFF suppresses that window for the line.
Use the union of selected rectangles or its complement [V2 553–555, 661–736,
1023–1029, 1075–1080], [V 569–644]. **Unknown** (U-5730) covers precision,
window edges and latch phase. [V 23–33, 927–931] lacks these later corrections.

**Documented** [V 1001–1048], [V2 242–243, 538–542, 1154–1164, 1179–1240,
1282–1298]. Text is a 64 × 32 word map at page × 4 KiB.
Bits 8..0 select a 32-byte 8 × 8 character in the 16 KiB bank,
15..9 its palette. Read high nibble first. Bitmap starts at video offset zero,
512 × 512 at four bits (low nibble first) or 512 × 256 at eight bits.
Add scroll and wrap. Shift 8C left four within 13 bits and clear the pen
field before adding the pixel. Both planes skip pen zero. The backdrop
survives zero and reverses line order under global flip.

## 7. Sprite processor

**Documented** [V 390–451, 466–473, 1641–1718], [V2 307–336, 1349–1385,
1498–1584, 1702–1784], [H 226]. Eight byte latches at even offsets from
500000 control a pair of surfaces per monitor. The reference checks commands
50 µs after blank ends. That delay and the list limit below are provisional
(U-5731).

| Offset | Operation |
|---|---|
| 00 | Write bit 1 erase displayed surface, bit 0 exchange surfaces and draw into the new back surface. Read bit 0 buffer identity |
| 02 | Status, normally FD in the model. Busy and overrun reporting need measurement |
| 04 | Readout reversal, bit 0 X and bit 1 Y |
| 06 | Bit 1 manual. Automatic mode requests both operations every frame or every other frame with bit 0 set |
| 08, 0A | Low pairs control indirect transparency. 0A bit 0 also enables shadow drawing |
| 0C | Bit 0 selects a 416-wide sprite viewport instead of 320, always 224 high |
| 0E | No assigned operation, reads FC |

Erase precedes exchange. Exchange latches controls and acts on both screens.
Clear the command after service. Reads at 04..0C reflect the latched controls
with upper six bits high and only bit 0 meaningful at 0C. Preserve pixel and
blend information together. The display has a frame of history even if the CPU
has overwritten all list RAM.

**Documented** [V 1515–1568, 1641–1718], [V2 1429–1705]. Begin at entry
zero. Entries are 16 bytes, indexed modulo 8,192. The reference bounds a pass
to 8,192 commands to contain loops. The first word's high pair selects draw,
clip, jump or end in ascending order. Begin with the whole viewport allowed,
no exclusion and zero displacement.

- Clip bit 12 replaces the inclusion rectangle using words 0..3, intersected
  with the viewport. Bit 13 replaces the excluded rectangle from words 4..7.
  Both use signed 12-bit top, bottom, left, right with inclusive bounds.
- Jump to the low 13-bit entry. Bit 13 loads signed 12-bit Y and X displacements
  from words 1 and 2. End stops the pass.
- Draw advances by one entry plus two more for an inline indirect table, even
  if any dimension is zero and the object draws nothing.

| Draw byte offset | Fields |
|---|---|
| 00 | Bits 13..8 indirect, inline, shadow, RAM source, eight-bit pixels, suppress end codes. Bits 7..4 reverse Y/X then apply Y/X displacement. Pairs 3..2 and 1..0 anchor Y and X |
| 02 | Height in high byte. Pitch in 32-bit fetches from bits 6..1 at four bits/pixel, 5..0 at eight |
| 04 | Destination height in low ten bits, fetch address bits 19..16 in 15..12 |
| 06 | Destination width in low ten bits. System 32 bank bits low to high from 11, 14. Multi 32 uses 13, 15 and routes bit 11 set to B |
| 08, 0A | Signed 12-bit Y then X |
| 0C | Low 16 fetch address bits |
| 0E | Colour and group bits, or low 13 bits select a table entry address in 16-byte units |

Anchors 2 and 1 place the first and last destination positions at the coordinate.
For 0 or 3 subtract half the last index rounded down. Flip the destination within
that extent. Take the source/destination ratio truncated to 16 fractional bits
per axis starting at zero. Clipping preserves sampling phase. A ROM bank holds
1,048,576 **32-bit fetches** (4 MiB), with bank number reduced modulo
populated banks in [V2 1510, 1568–1584]. RAM wraps at 32,768 fetches. Within
a fetch, consume the most significant pixel first, starting with the low-address
byte of RAM. Use the original row pitch after an early end.

**Documented** [V2 1429–1566, 1645–1705, 1878–1904, 2064–2076].
Direct colour replaces the low four or eight bits with the pen. Pen zero
does not overwrite. Modes 0..3 of mixer 4C retain colour bit 15, others set it.
With end codes enabled the maximum pen is suppressed at either edge of each
fetch and ends the row at the last position. Interior maximum pens remain data.
The indirect path tests zero at interior positions, and at edges when end codes
are disabled. A 16-word table translates the nibble or the upper nibble of
an eight-bit pen, retaining the lower nibble in the latter case. Control 0A
bit 0 forces the table result's top bit high.

For indirect transparency begin with 15 low bits. Reduce that width by the
number of ones in the low pair at 08 and by the numeric low pair at 0A.
Ignore the low nibble at eight bits/pixel. An all-ones value in the tested
bits leaves the surface untouched. A permitted shadow draw clears bit 15 of
the existing pixel. A normal draw replaces colour and blend eligibility.
Later writes therefore act on the prior sprite pixel before layer priority.

## 8. Palette and mixer

**Documented** [D 1027–1135], [D2 1189–1197], [V2 1790–1828, 1838–1984,
2038–2195, 2469–2502]. Multi 32 shares layer sources and the list walker.
It selects separate sprite surfaces, colour memory, mixer registers and
display enables. Disabling one output blanks only that one.

Each output has 16,384 palette words. Below byte offset 8000, R, G and B start
at bits 0, 5 and 10. Above it the same components have their high nibbles
at 0, 4 and 8 and their low bits at 12, 13 and 14. Preserve bit 15 across
views. Merge byte writes in the addressed encoding. With either bit 7 or 11
of mixer 4E set, apply the same strobes independently to the entry differing
in **word** bit 13. For example, writing red value 1 through the lower view
reads as 1000 in the upper view.

| Mixer offset | Meaning |
|---|---|
| 00..1E | Sixteen sprite group words |
| 20..2A | Text, BG0, BG1, BG2, BG3, bitmap in that order |
| 2C | Backdrop, fixed priority 1 |
| 30..3A | Blend controls for the same six planes as 20..2A |
| 3E | Offset mode per plane, sprite bit 6 and backdrop bit 8, common high selector bit 15 |
| 40..44, 46..4A | Two signed six-bit R/G/B offset triples A and B |
| 4C | Sprite group mode in low nibble, alternate palette base in next nibble, offset flag in bit 15 |
| 4E | Paired writes above, factor in 10..8, blend enable 11, pen priority 12 |

1. **Groups.** Mode low pair plus one gives the group width. Take that many
   consecutive bits down from bit 15 for modes 0..3, 14 for 4..B and 13
   for C..F. Colour uses the bits below the group, at most 14. Skip a sprite
   with low 15 bits all ones. The top two values within the colour mask
   request shadow on the next layer. Mode bit 2 also recognises cleared
   sprite bit 15 as shadow [V2 1878–1904, 2064–2076].
2. **Priority.** Highest low nibble wins. Zero suppresses an ordinary plane,
   and a zero-priority sprite falls behind the backdrop. Ties favour sprite,
   then the six planes in register order, then backdrop. With pen priority
   enabled, the next covered plane wins a tie against a leading sprite when
   its pixel bit 3 is set [V2 1908–1919, 1936–1975, 2079–2095].
3. **Lookup.** Bits 7..4 select a base in 1,024-word units. Sprite modes
   with low pair 3 take this field from 4C. Shift the pixel right by bits
   9..8 of its layer word, clear the low nibble and restore the original
   pen nibble. Add the base modulo 16,384 [V2 1910–1918, 1973–1979, 2098–2105].
4. **Fade.** Form a two-bit mode with 3E bit 15 above the plane selector.
   The flag is blend bit 14, or 4C bit 15 for sprites and 3E bit 14 for
   backdrop. Modes 0 and 3 choose A when set, B otherwise. Mode 1 gives
   no offset, mode 2 gives A only when set. Add before blending. Grayscale
   is unresolved [V2 1790–1807, 1865–1876, 1920, 1942, 1982] (U-5732).
5. **Alpha.** Test the next covered pixel only. Bits 6..13 of the upper
   layer's blend word admit the six planes, sprites and backdrop respectively.
   For a sprite underneath, compare its group with the low nibble using bits
   5..4 for equal, at most, at least or always. A sprite on top can also
   blend if its original 0E bit 15 is clear (also bit 14 clear in C..F),
   the lower layer enables sprites and its comparison passes the sprite's
   **priority**. “Always” excludes this reverse case. For factor f the lower
   pixel contributes (f + 1)/8 and the upper (7 − f)/8. Round down, then
   halve for shadow, clamp each component to 0..31 and shift left three
   for reference output [V2 1534–1537, 1810–1828, 1921–1930, 1983, 2107–2195].
   Separate highlight gain is **Unknown** (U-5732).

These rules prefer [V2] over [V 1813–1839, 1972–2065], which fixed the
high group bit in modes 0..3 and missed the reverse blend. The newer notes
cite *Rad Mobile*'s mirror and translucent logo as useful scene checks.

## 9. Sound and media

### Z80 buses and communication

**Documented** [D 881–1018, 1200–1254, 2276–2291, 2608–2621, 5427–5439],
[D2 914–1022, 1220–1272, 2267–2270, 2568–2572], [R 19–31], [M 153–173].
The payload travels through shared RAM. Separate interrupt strobes work in
both directions. The reference's F1 echo is explicitly a workaround, with
no evidence for an extra hardware command latch (U-5740).

| Z80 memory | System 32 | Multi 32 |
|---|---|---|
| 0000..9FFF | Fixed first 40 KiB of audio region, read only | Same |
| A000..BFFF | Selected 8 KiB page measured from region zero, read only | Same, six bank bits |
| C000..CFFF | PCM registers 0..8 write only repeated every 16 bytes, other offsets unused | C000 data, C001 voice, C002 register writes |
| D000..DFFF | R/W wave RAM window | Remainder of C000..DFFF MultiPCM aperture, reads zero throughout, no other writes established |
| E000..FFFF | R/W shared with main CPU | Same |

| Z80 I/O, low eight address bits | Function |
|---|---|
| 80..8F | YM3438 A, low pair selects address/data for part I then address/data for part II, read status |
| 90..9F | Same for B on System 32 only |
| A0..AF | Write program bank bits 5..0 |
| B0..BF | System 32 data bits 2, 0, 1 write bank bits 6, 7, 8 respectively. Multi 32 selects sample pages |
| C0..CF | Odd writes clear sound pending bits where data is zero. Address bit 2 also signals main source 2 |
| D0..D2, D4..D6 | Write source selection for sound slots 0..2 twice decoded |
| D3, D7 | Write slot mask, one inhibits |
| F1 | Reference reads back last byte written |
| Other ports | Reads high, no assigned write function |

Sound source 0 follows YM3438 A IRQ, including deassertion. B has no IRQ
route here. Source 1 is the main CPU strobe. Set all matching slots, then
the first unmasked pending slot drives INT and supplies twice its number on
acknowledge. [D 899–917] drives this vector for both. [D2 954–957,
2267–2270, 2568–2572] explicitly connects acknowledge only on System 32.
Keep the earlier Multi 32 vector as a test hypothesis (U-5740).

### PCM and FM

**Cross-checked** [O 23–35, 154–166, 201–214, 276–296, 333–346, 497–537,
635–664], [D 2279–2286, 2613–2616]. TopEmu already offers
`Config::YM3438` with CMOS pin transfer, all four live status ports and
CSM on load and overflow. This checks interface coverage only. Advance
one slot per six FM input clocks, 24 per FM frame. Normal status has busy
on bit 7 and B/A flags on 1/0. Reading leaves the flags set. A counts per
144 input clocks and B per 2,304. Feed the first instance's IRQ into the
controller. The existing time API counts Mega Drive reference ticks (§2 of
the plan).

**Documented** [R 19–31, 136–188, 215–269, 279–292], [W 6–50, 82–106,
140–163]. System 32 registers 0/1 set level and pan (left low, right high).
Pairs 2/3 and 4/5 hold little-endian step and loop. Register 6 sets the
start page, 7 bit 7 enables the chip, bit 6 selects channel in bits 2..0
when set or wave page in 3..0 when clear. Register 8 enables each channel
with zero. Add the step with 11 fractional bits. Bit 7 of a sample denotes
positive magnitude. FF fetches again at loop in the same frame. Another
FF there silences the voice. The Z80 fills 64 KiB of RAM through the 4 KiB
window. [R] reads it during playback while [W] describes FF on Marty.
Use [R] for the board window pending U-5740.

**Documented** [D 989–1000, 1249–1254, 5427–5435, 5874–5882],
[D2 1011–1022, 1254–1272, 5963–5969], [M 4–32, 41–173, 178–181],
[P 53–65, 81–122, 154–176, 343–407, 548–631]. Multi 32 connects one
Yamaha YMW-258-F (Sega 315-5560). Its sample bus fixes 000000..0FFFFF
and maps two 512 KiB windows at 100000 and 180000. B0 data bits 2..0
and 5..3 respectively select pages numbered from ROM zero. For `scross`
both revisions additionally attach a common-page write to **memory**
00B0..00BF. I/O still has the split selector. Trace both spaces (U-5741).

1. Voice select uses five bits. Each group of eight names seven successive
   voices and a hole. Register numbers above seven select seven in [M].
   Never address host memory through a hole. Invalid select behaviour is open.
2. Register 0 high nibble pans (0 centre, 7 right, 8 mute, 9 left).
   Writing 1 selects an instrument with register 2 bit 0 above the index
   byte, loads envelope and LFO defaults, and restarts an active voice.
   Register 2 bits 7..2 supply low pitch, register 3 low nibble high pitch.
   The upper nibble of 3 minus one, wrapped to signed four bits, gives the
   exponent on `1 + pitch/1024` source samples per output frame before LFO.
3. Register 4 bit 7 keys on and restarts. Clearing releases, immediately
   stopping at release F. Register 5 bits 7..1 attenuate, bit 0 selects
   immediate change over a ramp. Register 6 bits 5..3 and 2..0 set LFO rate
   and vibrato, register 7 bits 2..0 tremolo.
4. A descriptor starts at 12 times the index. The first three bytes give
   a big-endian start with 22 address bits and bit 22 selecting packed
   12-bit samples over signed eight-bit. Next come big-endian loop and
   negative length in samples (length = 65,536 minus stored word).
   Byte 7 gives vibrato settings. Bytes 8..10 pair high/low nibbles for
   attack/first decay, decay level/second decay, key scaling/release.
   Byte 11 gives tremolo. Packed pairs use the outer bytes as high eight
   bits and the middle byte's low then high nibble as low four bits.
   Interpolate previous and current samples and preserve fractional phase
   over loop wrap. Rate curves, unused flags and bank sampling need
   measurement (U-5741).

**Documented** [D 2276–2291, 2608–2621]. Route each System 32 chip in
stereo. Multi 32 assigns output 1 of both chips to left cabinet mono
and 0 to right cabinet mono. Treat reference gains as software choices.
Physical gain and filtering remain **Unknown** (U-5740).

### Set inventory and assembly

**Documented** [D 2848–2904 and lines below]. The SHA-1 identifies the
first main program member in the cited declaration, before lane placement or
repetition. It is a check on revision selection, never a whole-set signature.

| Gate | Set | SHA-1 | Lines in [D] |
|---|---|---|---|
| M1 | `spidman` | `d59654db1fc0ec4d5f8cda9000ab4bd3bb36cdfc` | 4901–4903 |
| M1 | `spidmanu` | `cff57e66d09682baf44aace99d698ad305f6a3d5` | 4943–4945 |
| M1 | `holo` | `3126041ba73f21fac0207bf5c63230c61180f564` | 4089–4091 |
| M2 | `radm` | `e0e011d7069745e9bf0395bc1375d0f8b9c46dab` | 4525–4527 |
| M2 | `radr` | `325a26a09475ddc828de71e71a1d3043f3959cec` | 4612–4614 |
| M2 | `f1en` | `6699c15dc1155c3cee33a06d320acbff0ab5ad11` | 3588–3590 |
| M2 | `alien3` | `677155a3ebdac6602525e06adb25d287eaf9e089` | 3184–3186 |
| M2 | `sonicp` | `c2ced1f3aee92b0e531d5cd7611d4811f2ae95e7` | 4857–4859 |
| M2 | `sonic` | `8f173cd5c7c817dcccdcad9be5781cfaa081d73e` | 4821–4823 |
| M2 | `arabfgt` | `70e9f9fa5f867f0455d62ff2690ad19055d79363` | 3309–3311 |
| M2 | `ga2` | `dc9d1f01770bd23ba5959e300badbc5093a149bc` | 3904–3906 |
| M2 | `brival` | `aca2a46ee1008e91c65a09e79c76d5175e7df5e8` | 3414–3416 |
| M2 | `darkedge` | `9cf670cf9a8691f259c75c1d9c6cb14e8a70bb72` | 3479–3481 |
| M3 | `titlef` | `7059a1d5c9364d836c1d922071a108cbde661e0a` | 5298–5300 |
| M3 | `orunners` | `1f9cb04b42b2d450be93400d9979a7910eaf05d1` | 4392–4394 |
| M3 | `scross` | `dca71f00d94898c0758394704d819e13482bf120` | 5019–5021 |

**Documented** [D 2848–2904, 3211–3212, 3321–3322, 3917–3918,
4083–4103, 4392–4419, 4901–4929, 5019–5048, 5298–5322].
Use distinct regions for main program, audio, tiles, sprites, samples,
factory settings and optional devices.

The [socket inventory](inventory.tsv) records the four launch sets.
**Documented, single-source** [D 4089–4114, 4525–4558, 4901–4929,
4943–4971]. Only declarative region and member metadata was used.
`source_line` refers to [D] at the pinned revision below. Sizes, offsets,
strides and copy counts are decimal bytes or counts. Erase values and
digests are hexadecimal. Each copy starts after `length × stride` bytes.
The loader uses FF as the initial fill. All populated regions cover every
byte. The empty `holo` tile region explicitly requires FF.

`radm` repeats the 128 KiB reset socket eight times, then interleaves a
pair of 512 KiB sockets. The audio sockets at 1 and 3 MiB share a digest.
Both addresses must be populated even when the archive has a single copy.
The 32 KiB auxiliary image participates in set identity. Its device is
outside the single-board model. The 128-byte factory image seeds the
serial array only on first use. The two four-player inventories differ
only at the first two program sockets. Their coin harnesses differ too.

- `spidman` fills the first MiB with two 128 KiB parts repeated four
  times each in their respective halves. The second MiB repeats an
  interleaved even/odd 128 KiB pair four times. Audio has four 1 MiB
  spans, first a 256 KiB member repeated four times, then three 512 KiB
  members each repeated twice. Tile bytes occupy four lanes. Eight byte
  lanes supply an 8 MiB sprite region. `holo` instead specifies a 256-byte
  erased FF tile region. The cabinet view flips vertically [D 5972].
- `orunners` interleaves two 128 KiB word lanes at offsets 0 and 2 every
  four bytes, repeating the pair four times, then uses two 512 KiB word
  lanes at 100000. Audio is 512 KiB. Tiles interleave two 2 MiB byte lanes.
  Sprites have two 8 MiB spans each with word lanes 0, 2, 4 and 6 every
  eight bytes. Interpret the result as big-endian 32-bit fetches. Two
  consecutive 2 MiB members supply samples. Preserve the sample holes in
  `scross` and `titlef` in place.
- `alien3` factory settings have SHA-1 `2fd818bc393fb96e945fa37a63c8a3c4aff2f79f`.
  The distinct 64 KiB device members for `arabfgt` and `ga2` have SHA-1
  `53e48066e85b61d0c456618d14334a509b354cb3` and
  `339169d164b9ed7dc3787b084d33effdc8e9efc1` respectively.

### Behaviour and quirks

**Documented** in the cited sections. Preserve these distinctions in tests.

1. Reset aliases the end of the **first** MiB (§§2–3).
2. A masked main request survives until a zero acknowledgement (§2).
3. A sound write can clear a slot and request a main interrupt together (§9).
4. BG0/1 scale while BG2/3 consume row tables. The same tables can clip (§6).
5. An inline sprite table consumes two more entries even on a hidden object (§7).
6. Paired palette writes and alpha enable overlap but have different masks (§8).
7. The second monitor changes sprite bank wiring and has its own output gate (§§7–8).

## 10. Known unknowns

| Ledger | Evidence still needed |
|---|---|
| [U-5720](../../unknowns/U-5720-system32-decode.md) | Bus decode and retention |
| [U-5721](../../unknowns/U-5721-system32-timing.md) | Main bus timing and interrupts |
| [U-5722](../../unknowns/U-5722-system32-controls.md) | Cabinet I/O |
| [U-5723](../../unknowns/U-5723-system32-devices.md) | Security daughterboards |
| [U-5730](../../unknowns/U-5730-system32-layers.md) | Layer addressing |
| [U-5731](../../unknowns/U-5731-system32-sprites.md) | Sprite buffering |
| [U-5732](../../unknowns/U-5732-system32-mixer.md) | Colour and priority |
| [U-5740](../../unknowns/U-5740-system32-sound.md) | Sound bus and analog output |
| [U-5741](../../unknowns/U-5741-system32-multipcm.md) | MultiPCM bus and voices |
| [U-5750](../../unknowns/U-5750-system32-outputs.md) | Multi 32 display and cabinet routing |
| [U-5751](../../unknowns/U-5751-system32-links.md) | Direct pair and communication boards |

## References

Numbers after a letter are source lines. MAME contributors, including Aaron
Giles (board and video) and Miguel Angel Horna (MultiPCM), tag `mame0280`,
commit `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`. Paths below start at `src/`.

- [D] [mame/sega/segas32.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/segas32.cpp).
- [V] [mame/sega/segas32_v.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/segas32_v.cpp).
- [H] [mame/sega/segas32.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/segas32.h).
- [L] [mame/sega/model1.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/model1.cpp).
- [C] [devices/cpu/v60/v60.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/cpu/v60/v60.cpp).
- [N] [mame/sega/s32comm.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/s32comm.cpp).
- [I] [mame/sega/315_5296.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/315_5296.cpp).
- [E] [devices/machine/eepromser.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/eepromser.cpp).
- [A] [devices/machine/msm6253.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/msm6253.cpp).
- [T] [devices/machine/upd4701.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/upd4701.cpp).
- [G] [emu/drawgfx.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/emu/drawgfx.cpp).
- [R] [devices/sound/rf5c68.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/rf5c68.cpp).
- [M] [devices/sound/multipcm.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/multipcm.cpp).
- [P] [devices/sound/gew.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/gew.cpp).

Later comparison, MAME contributors at `163c0f30944484b8689670514e2d4e06ffbf1f40`.

- [D2] [mame/sega/segas32.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/segas32.cpp).
- [V2] [mame/sega/segas32_v.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/segas32_v.cpp).
- [C2] [devices/cpu/v60/v60.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/v60/v60.cpp).

TopEmu at `88e33b6127c586705d982486c9ca258ef9913e63`.

- [O] [YM3438 configuration, timers and time API](../../../crates/top-opn2/src/lib.rs).
- [W] [RF5C68 interface and Marty assumptions](../../../crates/top-audio/src/rf5c68.rs).
