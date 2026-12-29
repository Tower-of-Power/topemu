<!-- SPDX-License-Identifier: MPL-2.0 -->
# SNK Hyper Neo Geo 64 hardware study

1997–1999 · Arcade driver proposal `hng64` · [Implementation plan and reuse audit](plan.md)

**Use the shared VR4300, with a different reset strap and a new bus.**
The strongest clock evidence is a 33.333 MHz input multiplied by three.
That makes CP0 Count run at about **50 MHz**. The emulator comparison
uses 50 MHz for the **processor**. These predict a factor of two difference
in a timer test. The second important distinction is between the main PCB,
the cabinet interface and its serial configuration. The four familiar
configurations below do not require four CPU boards.

## Evidence

[Clean-room policy](../../process/CLEAN-ROOM.md). Letters and decimal
line numbers refer to the [references](#references). **N** is `official`
for the NEC part. **P** is Guru's board survey, **W** a secondary account,
both `single-source` unless a specific bench observation is identified.
**M, H, G, V, S, A, D, X, T** are `single-source` comparison evidence
from one MAME revision. Multiple files there cannot establish consensus.
A citation governs its paragraph or table. **Inference** identifies a
deduction, **proposal** an engineering choice, and **unknown** links to
a measurement question. No board, game, firmware or emulator ran for this
study. No HNG64 baseline is designated in the project policy.

## 1. Board stack and cabinet variants

P 33–71, 100–140, 169–199, 219–251, 315–317, 381–387.
The cartridge sits across CON9/10. The common board holds the VR4300,
NEO64-SYS, CVR, memory, graphics, V53A, DSP, link processor and network
electronics. CAL faces the I/O board on CON2/3. That board carries the
Toshiba MCU, its dual-port RAM, EEPROM, battery-backed storage, clock,
video output and cabinet wiring. Connector and amplifier population
matter even when software sees the same ID.

| Cabinet configuration | Physical and electrical distinctions | Software and qualification evidence |
|---|---|---|
| Fighting Rev 1 | Early JAMMA-style edge, front volume control, auxiliary controls and separate audio path. LVS-IOJ has mono/three-channel population options and six-pin power. | Test *Samurai Shodown 64* and *Fatal Fury: Wild Ambition* separately. P reports stock IOJ accepts both Samurai games, and reports other fighters working after an EEPROM change. A Rev 1 label alone cannot predict Fatal Fury support. P 222–252, W |
| Fighting Rev 2 | LVS-JAM, five-pin power, separately selectable JAMMA/MVS controls and mono/MVS stereo. One stick and four actions per player. Verify fourth-button wiring on a JAMMA+ harness. P associates the auxiliary connectors with MVS mode. | P reports all four fighters. Include *Samurai Shodown 64: Warriors Rage* and *Buriki One*. The latter uses the stick to attack and two buttons to move. Preserve physical switches when remapping the panel. P 381–387, 407–428, M 1537–1591, W, B |
| Driving | LVS-IOJ with driving configuration, wheel, pedals, up/down shift, view and music controls, lamps and motor. Main-board network connector. | *Roads Edge* and *Xtreme Rally*. W reports an analog startup check. M 23–30 cites a roughly 40 s network check and wheel centering even in standalone use. P 222–248, M 1594–1645, 2378–2416 |
| Shooting | LVS-IGX with dedicated JST connections, six-pin supply, external amplification, three gun stations. | *Beast Busters: Second Nightmare*. Six aiming axes plus switches. Treat recoil and gun audio as separate signals. P 315–378, M 1648–1735, 2418–2455, A 321–335 |

**Why the accounts differ.** W divides systems into Fighting, Driving,
Shooting and Korean, then divides Fighting by wiring. P identifies three
interface PCB types and reports a successful IOJ/JAM EEPROM substitution
(P 232–240). This is evidence for configuration-dependent compatibility.
Record the PCB marking, harness, switch positions, MCU and EEPROM hashes
as separate observations. A mismatched combination can give a machine
code error. Let firmware make that decision (U-6431, U-6433).

**Korea.** P 62–71 and M 2728–2753, 3273–3282 identify four boot images
of 512 KiB each, Japan, USA, Export and Korea. The first three reportedly
change titles and language across the same game media. Korea has its own
image (CRC32 `ac953e2e`) and a Korean title for the first Samurai game.
W limits Korea to the Samurai pair. P qualifies that claim as hearsay.
No separate Korean GPU, CPU or verified acceptance matrix follows from
these sources. Test region independently of the I/O kit (U-6394).

## 2. Clocks, reset and physical decode

| Domain | Working evidence and consequence |
|---|---|
| Main CPU | P 106, 116 reports NEC D30200GD-100, MasterClock 33.333 MHz, both DivMode pins high. N pp. 55, 152, 164 gives PClock ×3, TClock ×1, Config.EC = binary 001, Count = PClock/2. Inference for this population is 99.999 MHz nominal and 49.9995 MHz Count. H 219–230 and M 2603–2609 instead select 50 MHz and 16 KiB for each cache. U-6390 |
| CPU internals | N pp. 32, 35–36, 152–153, 164–170, chs. 5, 11–12. Big-endian reset, MIPS III, 64-bit registers, 32 paired TLB entries, direct-mapped 16 KiB I and 8 KiB write-back D, 32-bit multiplexed SysAD. Prefer the part manual for D capacity. |
| Graphics | P 100–105, 116–119, 169–172 connects the 33.333 MHz source to GTE and a separate 50.113 MHz source to BGC. Two REN packages, TRI2, GTE, BGC, SPR and SCC are identified. The survey calls GTE a 2D transform device. Exact distribution of matrix, setup and pixel work is open (U-6401). |
| Sound | P 109, 118, 174, 187 gives a 32 MHz V53A source, 16 MHz internal rate and 33.868 MHz DSP marking. A 287–305 supplies 32 MHz to the V53A model and 33.8688 MHz to the DSP. Distinguish timer source from execution rate (U-6420). |
| Cabinet and link | P 107, 119, 273–279, 337–342, 407–413. MCU input 8 MHz, Epson RTC62423 at 32.768 kHz. KL5C80 input 10 MHz from 40 MHz divided by four. |

**Reset path.** N chs. 5–6, 9, M 1228–1250, 2603–2615. Reset
fetch at sign-extended `BFC00000` reaches boot flash at `1FC00000`
uncached. KSEG0 and KSEG1 each cover only the first 512 MiB of
physical space. Graphics, sound and communication targets above that
limit require a translation or a suitable wide kernel window. A blanket
29-bit mask would turn sprite writes into stores to low RAM.

### VR4300 physical map

M 1228–1299. Hexadecimal byte addresses, inclusive. R/W describes the
comparison interface. Holes, mirrors, write enables and wait states need
independent tests. Mapped extent alone gives no chip population.

| Range | Access and target |
|---|---|
| `00000000–00FFFFFF` | R/W work RAM, 16 MiB logical |
| `04000000–05FFFFFF` | R program cartridge, 32 MiB aperture |
| `1F700000–1F7010FF` | R/W system, raster and peripheral control |
| `1F701100–1F70111F` / `1F701200–1F70127F` | Interrupt controller / system DMA |
| `1F702100–1F70217F` / `1F7021C4–1F7021C7` | R/W clock / W candidate MCU strobe |
| `1F800000–1F803FFF` / `1F808000–1F8087FF` | R/W 16 KiB retained data / 2 KiB MCU exchange |
| `1FC00000–1FC7FFFF` | R BROM1 |
| `20000000–2000BFFF` / `20010000–20010013` | Sprite records / controls |
| `2000D800–2000E3FF` / `2000E400–2000EFFF` | W selective sprite clears |
| `20100000–2017FFFF` / `20190000–20190037` | Background maps and line data / controls |
| `20200000–20203FFF` / `20208000–2020805F` | Palette / transitions, mixing and aperture |
| `20300000–203001FF` | W 3D packet store |
| `20300200`, `20300210`, `20300214`, `20300218` | W submit, initialization, control and R status respectively, four bytes each |
| `30000000–3000000F` / `30000010–3000002F` | Frame controls, scale and displacement / texture wrap parameters |
| `30100000–3015FFFF` / `30200000–3025FFFF` | Two 384 KiB R/W frame windows |
| `60000000–601FFFFF` / `60200000–603FFFFF` | Suspected hole / R/W sound upload RAM |
| `68000000–6800000F` / `6F000000–6F000003` | Sound mailboxes / W sound run control |
| `C0000000–C0000FFF` / `C0001000–C0001007` | Link dual-port RAM / data, status, control and reset |

**Bus masters.** M 856–905. A copy from cartridge to RAM uses byte
addresses at DMA offsets `+04` and `+14`. The comparison starts on
`+24`, transferring one more 32-bit word than the programmed nonnegative
count, forward on both ends. Software also writes `+34/+44` and
`+4C/+5C`. The latter pair could start the operation. Status at `+54`
reads idle in the comparison. Neither instantaneous completion nor a
constant status establishes timing. Separate source read, destination
write, count update and release. Keep CPU cache visibility independent
of a DMA write (N ch. 11, U-6391).

**Interrupts.** M 928–970, 1010–1058, 1920–1957, 2158–2201,
2502–2508, G 65–93. A pending source drives external input 0 (IP2).
The lowest pending index wins at controller `+04`. A write of set bits
to `+1C` acknowledges the corresponding sources and exposes any next
winner. Candidates in decimal are 0 vertical blank, 1 raster, 3 list
completion, 11 link and 17 MCU. System offset `+100C` accepts a pair
of position writes. The comparison tests the first plus eight before
line 224, then requests blanking at 224. Writes to `+1074/+1084`
correlate with link and I/O service. Masking, simultaneous reassertion
and idle reads are unknown (U-6392). CP0 Compare has its own IP7 latch.

## 3. Media and persistence

P 131–138, 450–471, M 2772–3270. LVS-DG1 has positions for 96
32-Mbit devices. LVS-DG2 has 84 positions and supports 64-Mbit scroll
and sprite parts. A cartridge presents independent data paths to the
CPU, background, sprite, geometry, texture and sound units. The following
are **populated MiB** calculated from member lengths. Each also declares
four 16 MiB texture populations with repeated content. Physical copies
do not establish the number of independent rendering engines.

| Cartridge | PCB | Program | Scroll | Sprite | Vertex | Sample | Evidence |
|---|---|---:|---:|---:|---:|---:|---|
| Roads Edge | DG1 | 8 | 16 | 16 | 12 | 8 | M 2772–2830 |
| Samurai Shodown 64 | DG1 | 16 | 32 | 32 | 24 | 12 | M 2833–2907 |
| Xtreme Rally | DG1 | 8 | 16 | 16 | 12 | 12 | M 2908–2969 |
| Beast Busters | DG1 | 16 | 16 | 32 | 12 | 12 | M 2970–3037 |
| Warriors Rage | DG2 | 32 | 64 | 48 | 24 | 16 | M 3038–3117 |
| Wild Ambition | DG2 | 16 | 64 | 64 | 12 | 16 | M 3118–3187 |
| Buriki One | DG2 | 24 | 48 | 48 | 12 | 16 | M 3198–3270 |

**Byte order.** M 1740–1895, 2775–2829, 3041–3115. Program sockets
contribute byte-reversed 16-bit groups at offsets 2 and 0 of each
big-endian word. Scroll parts alternate bytes, sprite parts supply four
byte lanes. The scroll view pairs 32-byte blocks from opposite halves.
Vertex devices supply little-endian 16-bit lanes at 0, 2 and 4 of a
six-byte group. Textures and samples occupy contiguous runs. Identical
socket bytes may share storage after verification. Sparse sockets,
aliasing and physical RAM decode remain U-6395.

**Power domains.** P 111–122, 173, 273–279, 337–351, 407–422,
M 834–854, 907–919, 1240–1250, 2613–2615, 2728–2753, 3189–3194.
Both CPU boot and link firmware use MBM29F400B flash. The EPC1 holds
FPGA configuration. In-system programming is unconfirmed. Keep these
images immutable until a write path is established. The BR9020F holds
128 × 16 bits of I/O configuration. A separate 16 KiB window serves
statistics and credits. The four region-specific 16 KiB initialization
images listed for Wild Ambition fit that window, far exceeding the
serial part. Distinguish factory seed, operator save and blank power-up.
The clock presents a nibble in the low end of the word at
`1F702104 + 8 × register` for registers 0–15. The extra high bit
returned at register D in M lacks a confirmed source (U-6393).

## 4. Geometry and rasterization

**Submission.** M 1267–1283, G 55–133, 956–1041. A full upload
contains sixteen packets of sixteen 16-bit words. Write the store,
then issue `20300200`. A zero opcode ends this batch. Another may
follow within the same field. Submit bit 10 appears to enable the camera.
Software probes status bit 1 and high bits including 15. The comparison
returns zero and delays the completion IRQ by 4096 CPU clocks regardless
of work. That delay is a diagnostic comparison point. FIFO occupancy,
control bit 0, reset, acceptance and completion require U-6400.

| Opcode (hex) | Candidate state or action, words indexed from zero | Evidence |
|---|---|---|
| `0001` | View basis in 1–9, translation in 10–12. Signed fractions in units of 1/32768. | G 169–211, 1283–1295 |
| `0010` | Direction at 3–5 and strength at 9. Additional vector fields uncertain. | G 215–244 |
| `0011` | Texture displacement 1–2, axis scales 5–7, palette state 8. Retain across submissions. | G 65–73, 248–277, 373–390, 615–665 |
| `0012` | Projection scale and depth parameters 4–6, right, left, top and bottom at 10–13. Test 1–2 as candidate viewport offsets. | G 281–355 |
| `0100`, `0101` | Object flags, geometry pointer (2 high, 3 low), translation 4–6 and basis 7–15. Distinction unresolved. | G 395–455, 491–504, 983–992 |
| `0102` | Compact placement, with a possible second placement at word 8 when word 7 is one. | G 993–1026 |
| `1000`, `1001` | Unresolved state, including groups of indexed writes. | G 1027–1036, U-6401 |

**Geometry stream.** G 356–391, 462–568, 684–804. A pointer counts
six-byte groups. The candidate header covers seven groups and describes
four runs, each with a low address and count, sharing upper address
bits. A primitive begins with type, material and subpage words. A vertex
carries XYZ, one unresolved value and UV or color data. The 24-word
form shares a face normal, the 33-word form adds per-vertex normals.
Shorter continuation records reuse two vertices. Retain the previous
primitive, even when clipped. Bounds-check all counts and pointers
before fetching, including an orphan continuation.

**Transform.** G 382–390, 807–946, 1283–1295. Test object scale,
model basis and translation, optional view, then perspective projection.
Flag masks `0008` and `0010` suggest lighting and back-face rejection.
The comparison derives intensity per vertex from transformed normals
and light direction, clips in homogeneous coordinates and interpolates
intensity across the face (Gouraud shading). It can reject a face from
the first vertex alone. Test triangles straddling the eye and near
planes before adopting that shortcut. Internal precision, saturation,
winding and clipping order remain U-6401.

**Fragments.** G 560–666, 1209–1237, 1312–1440, 1488–1536. The
candidate material selects texture with bit 15, blend with 14, packed
four-bit texels with 12, and page with bits 3–0. The comparison uses
perspective-correct UV and light, a 1024 × 1024 coordinate space, low
nibble first for even columns, and 8-bit indices otherwise. Subpages
start on eight-texel boundaries and use two wrap exponents per page.
Test negative UV and seams. Pen zero discards a textured fragment
without changing Z. A strictly nearer sample wins. Flat polygons have
a direct color path. A surviving textured pixel carries an 11-bit
palette index, blend request and four bits of brightness to the mixer.
These are comparison semantics, including the depth tie rule (U-6402).

**Frame memory.** G 9–53, 1052–1116, V 865–928, 1164–1169.
Each CPU window could hold 512 × 256 × 24 bits. That arithmetic alone
cannot assign the remaining eight bits to Z. The comparison keeps CPU
window data apart from its raster targets, tests frame control byte
zero bit 0 for visibility and transition `+50` bit 16 for a blanking
clear. Control byte two changes around trails. Probe visibility of CPU
and raster writes in both directions, including scroll and scale,
before claiming page flips, readback or a particular Z format (U-6403).

## 5. Backgrounds, sprites and final picture

**Backgrounds.** M 1258–1265, V 50–113, 144–245, 269–340,
550–689, 1476–1492. Four 64 KiB map blocks each hold 16,384 entries.
The comparison uses 128 × 128 cells or a wide 256 × 64 arrangement for
large tiles. Entry bits 31–24 select palette, 23–22 flips, 21 animation
and 20–0 character address. The address unit fits an 8 × 8 four-bit
tile. A larger or deeper tile consumes multiple units.

| Offset from `20190000` | Comparison interpretation |
|---|---|
| `00`, `04` | Global dimensions, affine layout and split control, then animation enable (bit 16) |
| `08`, `0C` | Pair of layer controls each, lower numbered layer in upper half. Bits 15–12 mosaic, 11 uniform when set, 10 eight-bit pixels, 9 large cells, 8 wrap, 6 enable, 5 blend selection, 4–0 priority |
| `10`, `14` | Corresponding 14-bit scroll table bases in 16-byte units relative to `20140000` |
| `2C`, `30` | Character animation mask and replacement bits |

Line mode reads four 32-bit coordinates per row. V treats a zero low
byte as absolute and other values as displacements from the initial
position, with a row increment in Y. Independent horizontal spans per
line can produce a perspective floor. The uniform mode can also use
cross-axis increments for rotation. A raster interrupt can switch
between scenery and the floor mid-screen. Preserve writes at their
beam positions. Line flags, split edges and sampling phase are U-6411.

**Sprites.** M 1118–1164, 1790–1812, S 6–40, 44–79, 201–358.
The window fits 1,536 records of 32 bytes. Words 0 and 1 pair Y/X
position and zoom. Word 2 has an 11-bit sort value at bits 26–16,
an inline chain flag at bit 8 and two four-bit extents encoded one
below the tile count. Word 3 selects palette. Word 4 supplies character,
three-bit mixer group, blend, flips, checkerboard and mosaic. Resolve
chains as consecutive 16 × 16 characters or per-record selections.
Test ten-bit signed wrap after global offset, both zoom units, zero
zoom and transparent pens. Global bit 24 changes the candidate local
winner from greater-or-equal to strictly less. Two clear apertures
affect subsets of words in paired records. The exception for the
palette word and byte strobes needs testing (U-6412).

**Mixing contract for comparison.** V 126–134, 604–622, 692–747,
843–946, 1317–1386, 1422–1464. Resolve sprite overlap locally. Visit
tile priorities 31 down to 16, insert the 3D result, then 15 down
to 0. Within a priority, later layer numbers paint over earlier ones.
Sprite group *g* participates after tile priority *4g*. Thus group 4
is behind polygons and group 3 can cover them. Test this boundary with
translucent layers, since losing a lower source before blending leaves
visible holes. The comparison uses half-alpha for flagged polygons,
add or half-alpha for sprites, and opaque or additive tiles. Transition
`+4C` bit 16 appears to affect both sprite blend and 3D palette bank.
The common 4096-entry xRGB888 palette has eight candidate range
adjustments at `+28…+44` with two-bit controls at `+24`. Modes 2 and 3
add and subtract with channel saturation. Selection, fade order and
rounding are U-6413.

**Scanout.** P 307–312 reports changing sync with Warriors Rage on
the first interface, including 16.28 kHz horizontal and roughly 60 Hz
vertical (`hw-measured` for that observation only). H 219–230,
M 2177–2201, 2619–2627 and V 1388–1420, 1456–1464 model doubled
rows, a 768 × 528 grid and a programmable rectangle. Transition `+04`
sets origin and `+08` extent, X high and Y low. Zero extent blanks
output. `+48` reads blanking. The comparison assigns 59.430077 Hz
to 512 × 448 and 61.651673 Hz to 512 × 432. These rates are overrides,
not a derivation from its 25 MHz initial dot clock. Field parity,
actual totals and clock changes remain U-6410.

## 6. Sound processor and PCM

**Processor.** P 174, A 5–38, X 5–30. NEC µPD70236A combines a
V33A-class 16-bit x86 core in the V20/V30 lineage with on-chip
peripherals. The timer resembles a subset of the 8254, the interrupt
controller an 8259 and the asynchronous serial interface an 8251.
The DMA unit has a µPD71071-style mode and an 8237A-compatible mode.
External pins and software-selected address decoding matter even when
two devices have similar register layouts.

**Upload and interrupts.** A 5–38, 61–93, 111–195, 205–275,
M 1183–1225. The V53A starts held in reset. In upload RAM each
successive byte retains its address. A big-endian store of `11223344`
therefore yields little-endian words `2211` and `4433`. Making the
preceding 2 MiB writable changes where Xtreme Rally places the program.
The comparison ignores such writes and reads zero. Upper halfword
`55AA` at `6F000000` releases reset and `AA55` holds it. Sixteen
64 KiB windows select among 32 pages of upload RAM. Initial page
31 throughout places logical `FFFF0` at upload offset `1FFFF0`.
Distinguish board paging from V33A extended addressing (U-6420).

| V53A I/O (hex) | Effect in comparison | Evidence |
|---|---|---|
| `0000–000F` | L7A1045 interface below | A 240–249, D 249–255 |
| `0080` | Unresolved write | A 199–202 |
| `0100/0102` | Reply data/status, read by MIPS at sound port offsets 4/6 | A 205–238, M 1183–1225 |
| `0104/0106`, `010A` | Read command pair written at MIPS offsets 0/2. MIPS offset 8 bit 0 requests IRQ5. Write `010A` to acknowledge. Timer output 2 drives IRQ2. | A 205–275, M 1183–1225 |
| `0200–021F` | One word per window, low five bits select page | A 178–195, 240–249 |
| `FFF0`, `FFF8–FFFE` | Timer clocks, then base selection, enable and configuration for relocatable serial, timer, interrupt and DMA units | X 9–30, 145–166, 710–845 |

**L7A1045 L6028 DSP-A.** P 109, D 5–56, 249–275, 510–595,
698–752. The same part is reported in Akai samplers. It exposes 32
voices, stereo and eight individual outputs. The comparison derives
44.1 kHz from 33.8688 MHz divided by 768. At byte offset 0 select
voice in bits 4–0 and register in 11–8. Offsets 2, 4 and 6 access a
48-bit value low word first. Offset 8 bit 8 restarts a voice, bit 6
requests DMA. Offset C appears to update the selected register at once.
Zero versus replicated data is unsettled.

D 58–131, 316–505, 539–691. Register 0 addresses a 24-bit sample
position and selects storage. Readback includes fractional position.
Register 1 combines aligned end and 4.12 step. Register 2 describes a
loop by absolute start or scaled distance from the end. Registers 3–6
control level and filter envelopes with 8.8 rates and resonance.
Register 7 sets stereo levels and an independent send. The comparison
expands nonlinear ROM bytes before eight-point interpolation, or reads
signed 16-bit little-endian RAM samples, then applies resonant low-pass
filtering and gain. Check history at restart, loop overshoot, coefficient
precision, delay and feedback (U-6421).

A 276–335, D 698–797. The board supplies 16 MiB sample space and
128 KiB working RAM. DSP request connects to V53 DMA channel 3.
Word transfers share voice zero's cursor and advance without sample
interpolation. The comparison requests service every 64 DSP clocks.
Bus grants, completion and busy readback are U-6422. General routing
suggests front stereo plus rear and bass feeds. The gun configuration
instead routes individual outputs 2, 7 and 6 to stations 1, 2 and 3.
Board-specific matrix, DAC and speaker behavior remains U-6423.

## 7. I/O MCU and communications

**Firmware is available for LLE.** P 232–240, 273–279, 337–351,
407–422 and M 2720–2753 identify one dumped TMP87PH40AN image,
32 KiB, SHA-1 `5b742e8a0bbf4c0ae4f4398d34c7058fb24acc92`.
The original interface type is unidentified. Other boards bear
TMP87CH40N-4828 and the same SNK-IOJ1.00A label. M places the
image at `8000–FFFF`, while T 24–104 maps only `C000–FFFF` as ROM.
Preserve all bytes. Establish which half responds where and compare
mask revisions before asserting universal equivalence (U-6430).
The three 256-byte BR9020F images have distinct CRC32s, IOJ
`78b7020d`, JAM `dabec5d2`, IGX `af9f4287`. M does not implement
their serial exchange and substitutes a value at shared offset `600`
(M 971–989, 1066–1081, 2552–2573). A working MCU core alone cannot
validate board identification (U-6431).

**TLCS-870 and cabinet.** T 24–104, M 921–926, 1094–1114,
2321–2359, 2480–2589, 2631–2659. Ports 0–7 occupy bytes 0–7,
ADC control/result E/F, timers 10–1C, serial controls 20–23 and
interrupt enables/latches 3A–3D. Internal RAM spans 0040–023F.
Port 0 transfers exchange data, port 7 selects the high address
and strobes the low nine-bit counter. Its bit 7 falling edge is a
candidate return IRQ. Test command byte 0, high-half write at
`1F7021C4`, external interrupt 0, MCU copy of 64 bytes from offset
`200` for command `0A`, then acknowledgment. P 445–447 reports
the RAM interrupt pins disconnected (U-6432).

- M 1537–1591, 2321–2359. Port 1 selects an input or output bank
  for port 3. Test active-low directions, four actions, Start,
  coin, service and test contacts. The second player spans two
  banks in the comparison. Verify the shift and harness routing
  before treating that as a PCB fact. P 278, 342, 412–413 leaves
  the four-position DIP function uncertain (U-6433).
- M 1594–1645, 2378–2416. Test ADC 0 for steering (center 128)
  and 1/2 for accelerator/brake (rest zero), each eight bits.
  Gear changes are independent switches. Capture centering, feedback,
  coin counters and lamps as outputs (U-6434).
- M 1648–1735, 2418–2455. The lightgun-style controls are modeled
  as three reversed absolute X/Y pairs on ADC 0–5, each with trigger,
  pump and bomb. There is no beam timestamp in this comparison.
  Three starts and gun outputs appear at exchange offset `1C`.
  Verify recoil pulse versus lamp behavior (U-6435). The surveyed
  connectors and direct MCU path give no evidence for a JVS host.

**Separate network processor.** P 107–125, 136–140, M 693–831,
1293–1299, 1523–1533. The Kawasaki KL5C80A12 uses a fixed 128 KiB
flash view at `00000`, another banked at `20000`, 4 KiB dual-port
RAM at `40000` and 32 KiB RAM at `60000` with mirrors. I/O
`40–47` selects COM20020 ARCNET, `50–54` mailboxes/status, `72`
flash bank and `80` cabinet ID. MIPS sees 16-bit exchange words,
the link CPU reads low byte first. MIPS writes the high half at
`C0001000`, reads the low half to consume a reply. The link processor
consumes or publishes on high-byte access. At `C0001004`, bits 23–16
carry status/control (bit 1 enables reply IRQ), low byte bit 1 releases
reset. The comparison accelerates the CPU fourfold and delays MIPS
status polls. Neither adjustment establishes real timing. Trace the
FPGA, differential interface and controller on isolated and connected
cabinets (U-6440).

## Behavior and quirks

1. **Count and the CPU have different rates.** A passing Count test
   needs both the reset ratio and elapsed stall clocks (N pp. 152, 164).
2. **Program sockets interleave.** Consecutive program devices
   contribute opposite halfwords, while vertex addresses advance by
   six bytes (M 2775–2777, 2821–2825, G 491–504).
3. **Pending interrupts survive unrelated acknowledgments.** A source
   index read and a bit mask write have different encodings (M 928–954,
   2158–2175).
4. **An end packet terminates one submission.** Preserve camera and
   material state for later batches in the same field (G 65–88, 956–979).
5. **Depth has three meanings.** Polygon Z, sprite-local sort and
   composition priority resolve at distinct stages (G 1332–1403,
   S 254–335, V 843–946).
6. **A blank aperture need not stop the beam.** Keep raster service
   active during zero-size transitions as a proposal to test
   (V 1388–1420, M 2177–2201).
7. **Mailbox reads can consume a result.** A debugger peek must
   preserve the full flags (M 752–769, 797–826).
8. **A serial board identity differs from a game save.** Replacing
   retained statistics must leave the interface configuration intact
   (P 232–240, M 2748–2752, 3189–3194).

## Known unknowns

- [U-6390](../../unknowns/U-6390-hng64-clock.md) — VR4300 clock and reset.
- [U-6391](../../unknowns/U-6391-hng64-dma.md) — System DMA and bus grants.
- [U-6392](../../unknowns/U-6392-hng64-interrupt.md) — Interrupt controller.
- [U-6393](../../unknowns/U-6393-hng64-retention.md) — Backup and flash decode.
- [U-6394](../../unknowns/U-6394-hng64-korea.md) — Korean boot region.
- [U-6395](../../unknowns/U-6395-hng64-decode.md) — RAM and cartridge address lines.
- [U-6400](../../unknowns/U-6400-hng64-fifo.md) — Display list handoff.
- [U-6401](../../unknowns/U-6401-hng64-geometry.md) — Transform and primitive setup.
- [U-6402](../../unknowns/U-6402-hng64-fragments.md) — Texture sampling and depth.
- [U-6403](../../unknowns/U-6403-hng64-frame.md) — Frame storage and display.
- [U-6410](../../unknowns/U-6410-hng64-scan.md) — Raster timing.
- [U-6411](../../unknowns/U-6411-hng64-floor.md) — Background line data.
- [U-6412](../../unknowns/U-6412-hng64-sprites.md) — Sprite evaluation.
- [U-6413](../../unknowns/U-6413-hng64-mixer.md) — Layer mixer.
- [U-6420](../../unknowns/U-6420-hng64-v53.md) — V53A reset and timing.
- [U-6421](../../unknowns/U-6421-hng64-pcm.md) — L7A1045 voice arithmetic.
- [U-6422](../../unknowns/U-6422-hng64-dsp-dma.md) — DSP transfer timing.
- [U-6423](../../unknowns/U-6423-hng64-routing.md) — Cabinet audio.
- [U-6430](../../unknowns/U-6430-hng64-mcu.md) — TLCS-870 program space.
- [U-6431](../../unknowns/U-6431-hng64-eeprom.md) — Board identification.
- [U-6432](../../unknowns/U-6432-hng64-exchange.md) — MCU interrupt exchange.
- [U-6433](../../unknowns/U-6433-hng64-panel.md) — Fighting interface.
- [U-6434](../../unknowns/U-6434-hng64-wheel.md) — Driving controls.
- [U-6435](../../unknowns/U-6435-hng64-gun.md) — Gun stations.
- [U-6440](../../unknowns/U-6440-hng64-link.md) — KL5C80 and ARCNET.

## References

- **N** — NEC, [*VR4300, VR4305, VR4310 User's Manual*](https://static.wikitide.net/n64wiki/5/55/VR4300-Users-Manual.pdf),
  U10504EJ7V0UM00. Printed pp. 32, 35–36, 55 (table 2-2),
  152–153 (figure 5-16), 164–170, 259 and chapters 5–6, 9, 11–12.
  See also [TopEmu's VR4300 evidence](../../../crates/top-vr4300/src/lib.rs)
  and the [N64 comparison](../n64/hardware.md#21-processor-nec-vr4300).
- **W** — Arcade Otaku, [*Hyper Neo Geo 64*, revision 4724](https://wiki.arcadeotaku.com/index.php?title=Hyper_Neo_Geo_64&oldid=4724),
  Motherboard Versions and Motherboard Revisions.
- **B** — SNK, [*Buriki One* museum entry](https://game.snk-corp.co.jp/official/nbc/museum/buriki/),
  game description (`official` for attack by stick). Wikipedia,
  [*Buriki One*, Gameplay](https://en.wikipedia.org/w/index.php?title=Buriki_One&oldid=1389280474#Gameplay)
  (`single-source` for the two movement buttons).
- All file references below use [MAME revision
  7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src).
  The SNK study credits David Haywood, Angelo Salese, ElSemi and
  Andrew Gardner. P is a physical survey embedded in the same source.
  Line numbers in the text select evidence within these ranges.

| Ref | File and lines relative to that revision | Scope |
|---|---|---|
| P | `src/mame/snk/hng64.cpp:33–471` | Guru, PCB inventory, switches, kit swaps, sync |
| M | `src/mame/snk/hng64.cpp:8–30,693–1299,1523–1895,1920–2201,2289–2753,2772–3282` | Interfaces, interrupts, wiring, media declarations |
| H | `src/mame/snk/hng64.h:219–230` | CPU and initial screen constants |
| G | `src/mame/snk/hng64_3d.ipp:9–133,169–1041,1052–1237,1283–1536` | Submission, transforms, raster, frame access |
| V | `src/mame/snk/hng64_v.cpp:50–340,550–947,1164–1169,1317–1492` | Backgrounds, composition, scanout |
| S | `src/mame/snk/hng64_sprite.ipp:6–79,149–411` | Sprite attributes, chaining and sort |
| A | `src/mame/snk/hng64_a.cpp:5–38,61–335` | Audio board, banking and signal paths |
| D | `src/devices/sound/l7a1045_l6028_dsp_a.cpp:5–131,249–275,316–797` | R. Belmont and O. Galibert, voice interface and transport |
| X | `src/devices/cpu/nec/v5x.cpp:5–30,145–166,710–884` | NEC V53A peripherals |
| T | `src/devices/cpu/tlcs870/tlcs870.cpp:24–104,121–122` | Toshiba program and peripheral decode |
