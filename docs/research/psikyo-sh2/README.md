<!-- SPDX-License-Identifier: MPL-2.0 -->
# Psikyo SH-2 arcade boards

2027-01-01 · [Issue #5275](https://github.com/Tower-of-Power/topemu/issues/5275) · [Implementation plan](plan.md) · [Questions U-6500–6539](../../unknowns/RANGES.md)

**Start with Strikers 1945 II.** It exercises the common
SH-2 and sound bus, serial settings and a rotated monitor. Its service
display gives an early check on line effects. The PS4 needs a different
video device even though the CPU, RAM size and sound chip look familiar
[S:962–983,1405, V:27–30, D:8–31,268–291].

## Evidence

The [keys below](#references) identify pinned files. Numbers after a key
are one-based lines. **All hardware claims, including tables and calculations,
are single-source unless labelled otherwise.** This includes PCB notes reported
by a driver author and results obtained by running an emulator. FBNeo credits
the MAME video work [R:1–4]. Agreement there counts once. The SH7604 manual
is **official** for the processor. **Media observation** means a local size,
layout or digest check against the stated set, without inference about the
PCB. **Unknown** links to a measurement question. A comparison below is a
reproducible starting point for tests. No board was measured for this study.

## 1. Board revisions and clocks

Originals use one Hitachi HD6417604F28, a custom Psikyo video chip, two
DRAMs, a 93C56-family EEPROM, a 3771 reset supervisor and a Yamaha
YMF278B-F. The SH-2 drives the synth directly. The board drawings show a
57.2727 MHz oscillator and give the CPU and Yamaha input as half that,
28.63635 MHz. The boards have separate program, graphics and sample buses
in the comparison maps. Only the diagnostic window exposes graphics to
the CPU. [S:14–51,154–186,219–251,281–314,526–571, D:8–36,67–125,268–299]

| PCB | Video and memory | Population and cabinet differences | Evidence |
|---|---|---|---|
| PS3-V1 | PS6406B, two HY514260 and two 62256 | U17/18 program, optional U16, sound U32, JP5 region pads, YAC513 and HA13118 | S:154–205 |
| PS5 | PS6406B, two M514260 and two 62256 | PS5-1 PAL, U16/17 program, U1 data, U9 sound, JP4, YAC513. Decode moves I/O, video and data | S:219–262,537–571 |
| PS5V2 | PS6406B, two SM81C256 and two 62256 | PS5 map. U21/22 program, optional U23, U52 sound, JP3. Surface and socketed graphics on different edges. Drawing labels YAC516 | S:281–334,555–579 |
| PS4 (V3 drawing) | PS6807, two 814260-70 (256K × 16 each) | U22/23 program, U1 data, U10/19 samples, JP4, 93LC56, twin HA13118 amps and volumes, TD62064/TD62003 drivers. YAC516 clock given as crystal/4 | D:61–125 |
| BM1045 and SK000420 | Strikers III conversions, distinct maps | Separate profiles. The original component list cannot identify these boards | S:581–605,904–922,1148–1200, §6 |

The general notes say YAC513 even where the site drawing says YAC516.
Treat DAC, connected pins and analogue gain as [U-6522](../../unknowns/U-6522-psikyo-audio-path.md).
PS4 CN7/CN8 carry the extra display and player wiring. One head can be
connected alone. The Mahjong edge and JAMMA edge are alternatives [D:110–114].

The older 68020 boards could share the OPL4 model on equipped revisions,
cabinet concepts and the Arcade loader. Their sound CPU, ports, video and
protection need their own study. One earlier configuration uses 33.8688 MHz
[P:439–457,1263–1287,1718]. It cannot set the clock for these boards.

### Raster and interrupt contract

| Profile | Native active area, before turning the monitor | Reported sync | Comparison schedule |
|---|---|---|---|
| PS3-V1, PS5, ordinary PS5V2 | 320 × 224 | 15.27 kHz, 60 Hz | S:185–186,250–251,313–314,849–885 uses 512 × 256 at 60 Hz |
| PS5V2, both TGM2 revisions | 320 × 240 | S:895–902 reports measured 16.165 kHz and 61.68 Hz | 57,272,727 / 8 pixels/s, 443 dots × 262 lines, active from (0,0), using exact division for these estimates. 16,160.476 Hz horizontal, 61.681206 Hz vertical, 464,264 CPU clocks/field |
| PS4 Mahjong | Two 320 × 224 | 15.68 kHz, 60 Hz on V3 | Two 320 × 256 surfaces, 60 Hz, explicit zero-duration blank in D:529–571 |
| PS4 quiz and both Lode Runner revisions | Two 320 × 240 | Same driver, no separate measurement | D:573–579,786–793 changes only the visible rows |

The 60 Hz surfaces imply 15.36 kHz for 256 lines. Neither quoted horizontal
rate matches. The 240-line single-screen mode also has a small discrepancy.
S:350,852,874 uses 57,272,727 Hz and D:532,562 uses 57,272,700 Hz before
division. Retain the ratios and distinguish observed totals from configured
geometry. Actual blanking, pixel clock, mode pins and relative phase of
the two heads remain [U-6500](../../unknowns/U-6500-psikyo-raster.md).
Never infer the hardware dot clock from the backing width.

* **PS6406B.** Vertical blank asserts external level 4. A write with both
  bits 23 and 22 clear at video +5FFDC clears it in S:367–380,531,854.
  The handler reportedly writes 00 then C0 on the +5FFDD lane. Read bit
  zero may affect pacing, yet the read handlers below supply no such model.
  FBNeo accepts an additional byte address on PS3 [F:367–372,460–464].
* **PS6807.** Only the left screen requests level 4. The comparison holds
  it through CPU acknowledgement. It gives writes at 03003FE4 no clear
  function [D:165–168,275–277,534]. Yet the level 4 handlers of all eight
  PS4 programs write byte 03003FE5 as those of PS3 write +5FFDD, which
  suggests the same function (U-6502). Neither driver configures a
  separate horizontal interrupt or a second per-field CPU interrupt.
* **All originals.** Yamaha timer IRQ drives level 12 [S:874–876,
  D:562–565]. Keep pending sources independently. In SH7604 automatic
  vector mode levels 12 and 4 select vectors 70 and 66. The higher
  unmasked level wins. Acknowledging sound can expose a still-pending
  video request. Sample at eligible CPU boundaries, respecting delay
  slots and mask changes [H §§4–5, T:61–87, **official** for CPU rules].
  Pin qualification, status, acknowledgement and rearm are
  [U-6502](../../unknowns/U-6502-psikyo-irq.md).

## 2. SH-2 address space

Hex byte addresses, inclusive. Use big-endian lane order. Preserve the
width and byte enables of a transfer, especially across adjacent ports.
The comparison maps expose program at 00000000–000FFFFF and 1 MiB work
RAM at 06000000–060FFFFF on all originals. Cache-through aliases add
20000000. Leave purge, cache arrays and on-chip I/O inside the CPU.
[S:519–579, D:268–299, H §§7–8, K:8–22]

| Function | PS3-V1 | PS5 and PS5V2 | PS4 |
|---|---|---|---|
| Auxiliary program/data, logical image offset 100000 | 02000000–020FFFFF | 05000000–0507FFFF | 02000000–021FFFFF |
| Video base V | 03000000 | 04000000 | 03000000 |
| Extra graphics test read | 04060000–0407FFFF | — | — |
| Yamaha, eight byte positions | 05000000–05000007 | 03100000–03100007 | 05000000–05000007 |
| Inputs I | 05800000–05800003 | 03000000–03000003 | 05800000–05800007 |
| Region and serial read | I+4..7 | I+4..7 | V+3FE0..3FE3 |
| Serial write | I+4 | I+4 | V+3FE1 |
| Sample bank word, panel select byte | — | — | 05800008–09, 0580000A |

| Offset from V | PS6406B | Offset from V | PS6807 |
|---|---|---|---|
| 00000–0FFFF | 32 shared video banks | 0000–37FF | Objects and list |
| 40000–44FFF | RGBx palette | 3FE4–3FEF | Control, flips, graphics page |
| 50000–501FF | 256 zoom words | 3FF3, 3FFB | Head attenuation bytes |
| 5FFDC–5FFDF | IRQ write, supervisor/status read | 3FF4–3FF7, 3FFC–3FFF | Head clear colours |
| 5FFE0–5FFFF | Eight control longs | 4000–5FFF | Shared RGBx palette |
| 60000–7FFFF | Graphics read page, 128 KiB | 6000–7FFF | Graphics read page, 8 KiB |

PS3 reads at V+5FFDC service a watchdog in the reference. PS5/V2 replace
the read with an inert one despite the reset part on the PCB. PS4 leaves
V+3FE4 reads inert and models no external watchdog feed. Keep this reset
path separate from the on-chip watchdog. The feed, deadline and reset
scope are [U-6503](../../unknowns/U-6503-psikyo-reset.md).
[S:543–546,566,856,879–885, D:88,106,275–277,523–539]

**Waits.** The SH7604 basic external transfer starts at two clocks, with
port width, memory type, turnaround, refresh and external WAIT affecting
completion. Four areas start at 00000000, 02000000, 04000000 and 06000000.
Consequently PS5 I/O and data do not have the same area assignment as on
PS3. Decode BCR1/BCR2, WCR and MCR and account for narrower beats once.
Power-on defaults are documented in H §7 table 7.2 [T:95–111, **official**].
No per-device Psikyo wait table follows from these maps or the direct
RAM optimizations [S:1378–1397, D:514–517]. Mode straps, chip selects,
refresh loss and arbitration are [U-6501](../../unknowns/U-6501-psikyo-bus.md).

### On-chip boundary

Read the power-on PC and SP at 0 and 4. A manual reset with NMI low
uses 8 and 12 and preserves selected bus control state. A board reset
button alone does not establish that pin condition [H §4, T:52–59,
**official**]. **Media observation.** After the §6 lane assembly, all
24 sets have an initial PC in the first MiB and a stack pointer
in or at the upper boundary of work RAM. The second pair repeats the
first for the six PS3-V1 sets, both Gunbird sets and all eight
PS4 sets. For all three Strikers III sets and the five PS5V2 sets,
the second pair differs and fails this address-class check. This makes
the choice of reset pins testable. It does not identify their wiring.

| CPU facility | Contract to preserve on the board |
|---|---|
| Cache and bus | CCR at FFFFFE92 controls allocation. Distinguish instruction fills, data, uncached I/O and data-array RAM. DMA does not update cached lines |
| INTC and timing | Programmed priorities and vectors compete with the two external levels. A masked wake source cannot advance a sleeping CPU simply because a field ended |
| DMAC | Two channels from FFFFFF80, DMAOR at FFFFFFB0. Auto-request can run without any external device. Honor retained bus and completion IRQ even while the CPU waits |
| DIVU, FRT, WDT | Keep the division window at FFFFFF00, timer at FFFFFE10 and watchdog at FFFFFE80. Result latency, compare, overflow and reset can matter during polling |
| SCI, UBC and refresh | Keep SCI and break registers CPU-visible and handle programmed refresh. No external serial peer, capture trigger or external DMA wiring follows from these board maps |

CPU behaviour is **official** where specified in H §§5–14 [T:34–45,61–111,
K:8–22, TopEmu at T revision, `crates/top-sh7604/src/dma.rs:4–16,22–30`].
External connections and actual use by the games remain U-6501–6503 and
U-6506. Separate a register implemented by the processor from a device
observed in use by a particular program.

## 3. PS6406B display

### Memory, formats and registers

The same graphics bytes supply objects and tilemaps. A 16 × 16 tile uses
128 bytes at four bits per pixel (high nibble first) or 256 at eight bits.
The transparent pen is zero. Palette entries hold R, G, B in descending
bytes with a spare low byte. There are 5,120 addressable longs. Both depths
select a base every **16** colours. The comparison wraps background indices
to 12 bits. Object lookups can reach beyond entry 4095. Test the upper
palette with large bases and nonzero eight-bit pens [S:352–355,528–533,869,
V:208–219,274–295,379–380,987–1015].

Control offsets below start at V+5FFE0 [V:11–79, Hdr:104–113, S:383–393,843–846].

| Offset | Visible effect or test hypothesis |
|---|---|
| 00, 04 | Eight opacity selectors, in byte order |
| 08 | High four nibbles translate four object priority classes. Low nibble places the final line effect. Middle fields unresolved |
| 0C | Bits 15:14 are flip candidates, 7:6 height candidates. The comparison fixes geometry at launch |
| 10 | Low 12 bits select diagnostic graphics page. Bits 15:12 may affect object storage |
| 14 | No demonstrated field decode |
| 18 | One byte per layer, most significant first. Bit 7 selects line control, low seven choose the control bank |
| 1C | Top byte selects fill bank. Four nibbles from bit 15 down enable each layer (8), select eight-bit pixels (4) and double height (1) |

A bank is 800 hex bytes. The conventional object area takes banks 0–6,
the list takes 7, and fills often take 8. The rest can change function.
Games switch between banks 0A and 0B for parameter buffering. Treat the
allocation and the fourth layer as test hypotheses
[U-6510](../../unknowns/U-6510-ps6406-registers.md).

### Object fetch and scale

A list starting at byte 3800 has room for 1,024 big-endian halfwords.
Bits 9:0 index 16-byte descriptors. Bit 14 terminates **after** the indexed
object. A nominal ten-bit index can reach the list itself. Bound all
reads and record the overlap case [V:782–858].

| Descriptor long | Fields |
|---|---|
| 0 | Signed ten-bit X at 9:0, Y at 25:16 |
| 1 | X and Y zoom indices at 7:0 and 23:16. Width and height minus one at 11:8 and 27:24. X/Y reflection at 15/31. Background comparison class at 13:12. Possible object group at 29:28 |
| 2 | Tile index 18:0, opacity index 22:20, eight-bit mode 23, palette base selector 31:24 |
| 3 | No use established |

Tiles increment across each row and then down. Reflect the whole rectangle,
including tile order. Sample step is a 16-bit value per axis with 400 hex
equal to one source pixel per destination pixel. A step of 200 doubles
extent. Round the scaled extent to the nearest pixel in the comparison,
keep phase across tile boundaries and clipping, and skip zero steps there.
No angle, pivot or affine matrix appears in the format. Two flips give a
half turn. Cabinet rotation happens later. Fractional origin, arbitrary
rotation support, zero step and clipping are [U-6511](../../unknowns/U-6511-ps6406-sampling.md).
[V:99–116,343–391,571–645,873–917]

### Line fetch and composition

A tile bank holds 32 columns × 16 rows of 32-bit entries, in row order.
Bits 18:0 select the tile and 31:24 the palette. A tall map uses the next
bank for the lower 256 pixels. A control bank contains two arrays of 256
longs at 000 and 400. In fixed mode layer n uses slot 252+n in both.
In line mode use the output row. The first long holds nine-bit X and Y
scrolls starting at bits 0 and 16. The second holds priority, horizontal
zoom, alpha and tile bank in descending bytes. The comparison accepts
tile banks 0A–1F. Changing the control row can switch maps mid-frame.
[V:227–280,301–327,992–1006]

Subtract Y scroll and wrap at 256 or 512. Zoom byte z gives a nominal
horizontal magnification of (64+z)/64. The reference truncates the
reciprocal step to ten fractional bits, subtracts X scroll after scaling
and wraps at 512. Varying Y by line can repeat or omit source rows.
No independent vertical scaler is established. Use the Strikers II test
and late stages, Strikers III stages 7–8, Daraku and the Sol Divide final
boss as line-sensitive comparisons [V:27–30,95–116,258–277,1027–1032,
U-6511].

1. Start a line with the upper RGB bytes of its fill word. The meaning
   of the low byte is open. The second half of this bank supplies the
   overlay for that row [V:920–984].
2. Compare priorities in ascending order 0–7. At equality the reference
   draws objects, then layers 0 through 3, then the overlay. It retains
   list position at each covered object pixel so an earlier object at a
   higher layer priority cannot automatically erase a later one.
   Bits 29:28 might change this. Check Daraku's full-screen flash and
   TGM2 under load [V:81–106,132–181,879–917,1070–1088].
3. For objects and backgrounds, alpha bit 7 selects per-pen coverage.
   Otherwise low six bits run from opaque at 0 to transparent at 63.
   Per-pen mode leaves 01–BF opaque and fades C0–FF from full to zero.
   The overlay uses a different rule. Bit 7 replaces the row, zero leaves
   it alone and intermediate values give a source weight of low seven
   bits divided by 128 [V:261–295,893–901,973–984,1016–1025].
4. The reference captures the list **and decoded descriptors** on entry
   to vertical blank. It still looks up scales, alpha, palette and line
   parameters when drawing. FBNeo buffers the first 16 KiB after drawing.
   Neither establishes when silicon fetches each resource
   [V:821–858,873–901,1091–1097, F:789–805].

Priority limits, ties and colour arithmetic are [U-6512](../../unknowns/U-6512-ps6406-mix.md).
Fetch windows for both chips are [U-6504](../../unknowns/U-6504-psikyo-fetch.md).

## 4. PS6807 and the two monitors

**The split is by object list entry.** Both heads address the same tile
ROM and the same 2,048 palette words. A head can draw tile zero and use
the same colour as its neighbour. Each has a separate clear colour,
flip and brightness control. There is no evidence for a fixed half-ROM
or half-palette per monitor. The reference draws backgrounds as ordinary
objects against a solid fill. It implements no tilemap, row transform,
object zoom, angle or alpha stage [D:21–23,140–153,183–227,539–557,
W:38–129].

* At V+2C04 there are at most 1,534 halfword list slots through 37FF.
  Bit 13 routes to head 1 when set, head 0 otherwise. Bit 15 skips the
  object. Bit 14 ends the shared traversal after this entry even if skipped
  or on the other head. The low ten bits select an eight-byte descriptor.
  The two preceding halfwords may identify separate starts. Their function
  and the apparent spare descriptor range remain open [W:40–75,118–123].
* The low and high halves of the first long hold X and Y respectively.
  Each packs a signed ten-bit coordinate and a top nibble giving tile
  count minus one. The second long has tile 18:0, palette selector 29:24,
  X flip 30 and tentative Y flip 31. Draw consecutive 16 × 16, eight-bit
  tiles across then down, with pen zero transparent and later entries
  covering earlier ones. Selector spacing is **32** colours. The top
  windows can extend beyond 2,047. Confirm wrap before using that sum as
  an index [W:77–129].
* V+3FE8 bits 31 and 23 flip the respective outputs about the active
  edges. The low bytes differ between heights. V+3FEC selects the
  diagnostic graphics page. D:229–241 uses 13 bits, W:15–28 describes
  12. The larger value reaches 64 MiB with an 8 KiB page. Neither
  reaches all 128 MiB of the allocated Hot Gimmick 4 region [D:667–684].
* The upper three bytes of each colour long are RGB. A palette write
  affects both views. Comparison attenuation ranges from full at 00 to
  black at 7F and saturates above that. It applies to palette entries,
  excluding the extra clear pen. Independent component controls are
  conjecture. The renderer consults live RAM separately for each view
  [D:140–147,183–227]. Keep the outputs at one emulated instant even
  when presenting only one.

Track routing and controls in [U-6513](../../unknowns/U-6513-ps6807-list.md),
palette and brightness in [U-6514](../../unknowns/U-6514-ps6807-colour.md)
and page decoding in [U-6505](../../unknowns/U-6505-psikyo-rom-decode.md).

## 5. YMF278B (OPL4)

### Port and time domains

The CPU uses offsets 0/1 and 2/3 for the low and high FM address/data
pairs, 4/5 for wavetable address/data. Read status at 0 and wavetable
data at 5. The map reserves eight bytes. No function is demonstrated for
6/7. In the high bank, 105 bit 0 selects extended FM (NEW) and bit 1
enables wave writes (NEW2). Test the first status read after reset and
after NEW2 rises separately. YMFM expects an identification response
(06, 00 or 02 depending on mode), then timer flags, IRQ, load in bit 1
and busy in bit 0. OpenMSX also reports a one-read indication but differs
on status mirrors, address latches and reads in compatibility mode.
[O:1651–1659,1681–1888, OH:204–222, B:70–107,139–212, Y:1128–1141,1513–1523]

Use Yamaha input clocks as the unit. The FM engine advances once per
684 clocks (36 operators × 19), about 41,866 updates/s. Wave and output
advance once per 768, about 37,287 samples/s. There are 192 FM updates
per 171 output samples. Preserve the relative phase across fields.
Using a fixed 44.1 kHz would change pitch and timer synchronization
[OH:119–137,735–768, O:1895–1936, S:874, D:562].

| Operation | Comparison boundary | Confidence and evidence |
|---|---|---|
| FM data, ordinary wave data | Busy for 56 and 88 clocks respectively | O:1775–1791,1828–1848, B:10–39,139–194 |
| Wave header request | Load indication lasts 13 output periods (9,984 clocks) in YMFM. OpenMSX estimates 10,000 clocks | O:1836–1847, B:34–39,148–151 |
| Selects and memory registers | OpenMSX models busy on selection and faster wave memory access (28 write, 38 read). YMFM charges ordinary data writes | B:13–32,76–91,145–163, O:1763–1848 |
| Timer A and B reload | (256 − register 02) × 2,736 clocks and (256 − register 03) × 10,944 clocks | **Consensus** on nominal divisors [OH:125–136,204–213, FM:1474–1526, E:50–63] |

FM 04 bits 0/1 start A/B. Bits 6/5 mask and clear their respective
flags. Bit 7 clears interrupt status independently of a fresh start.
Overflow sets status 6/5, unmasked pending status raises bit 7 and level
12, and running timers reload. Time must advance without audio output.
Check stop versus flag clear, both timers expiring together and the first
B interval. YMFM includes a free-running divider phase [FM:1505–1589,
Y:540–559,1089–1107]. Exact status and edge behaviour are
[U-6520](../../unknowns/U-6520-opl4-ports.md).

### Synthesis and wave memory

* **FM.** Two banks of nine two-operator channels. Register 104 couples
  up to six pairs into four-operator channels. Preserve connection and
  feedback, key transitions, block/F-number, multiplier, envelopes and
  rate/level scaling, eight wave shapes, tremolo, vibrato and four output
  enables. BD switches three channels to five percussion voices with
  phase and noise dependencies. Bank-local A0/B0/C0 groups control pitch,
  key and routing. Operator groups start at 20, 40, 60, 80 and E0 and
  have holes. Reset starts in compatibility mode [OH:51–136,155–166,201–246,
  Y:783–849,1090–1141,1340–1446,1584–1613].
* **Wave.** Twenty-four slots share a 22-bit byte bus. Register 02 selects
  memory access, memory type and header bank. 03–05 hold address high
  to low and 06 transfers a byte with auto-increment in memory mode.
  The board supplies memory for both playback and inspection [WH:109–158,
  A:676–715, M:736–815].
* The ten groups of 24 registers beginning at 08, 20, 38, 50, 68, 80,
  98, B0, C8 and E0 carry wave low, wave high with pitch low, octave
  with pitch high and pseudo-reverb, total level with direct/ramp, key
  with damping/LFO reset/output/pan, LFO speed with vibrato, attack
  with decay, sustain level with second decay, rate correction with
  release, and AM depth [WH:124–149, A:68–148,264–344,493–540].
* Writing the low wave number loads a 12-byte header. Normally header
  n starts at 12n. For n ≥ 384 and nonzero bank b, use b × 512 KiB plus
  12(n − 384). The leading two bits select format, then 22 bits give
  byte start, followed by big-endian loop and negated end in sample
  units. The last five bytes initialize the five groups from 80 through
  E0. Readback matters [A:397–434,690–715, M:615–650].
* Formats 0, 1 and 2 give signed 8, packed 12 and big-endian 16 bits.
  In each three-byte pair of 12-bit samples, outer bytes hold the high
  eight bits. The middle byte supplies the first low nibble then the
  second high nibble. YMFM fetches the current integer sample. OpenMSX
  interpolates toward the next, including across a loop, and treats some
  gain stages separately [A:310–344,546–569, M:443–480,515–566].
  Fractional playback, reserved formats and clipping need
  [U-6521](../../unknowns/U-6521-opl4-output.md).
* Preserve three stereo pairs through the chip interface. YMFM separates
  the secondary FM and wave pairs and mixes the primary pairs with
  independent left/right attenuation (F8 FM, F9 wave) into a third,
  clipping to signed 16-bit. PS3/5/V2 route all outputs to mono in
  the driver. PS4 sums even channels to speaker 1 and odd to speaker 0.
  Confirm the actual cabinet assignment with isolated tones [O:1895–1936,
  S:871–876, D:559–571, U-6522].

### Board sample selection

Single-screen sets expose one 4 MiB region with no bank port. Dragon
Blaze and Gunbarich populate 2 MiB. The upper half's electrical response
is open [S:1231–1235,1273–1277, U-6505]. PS4 divides the same bus into
four independent 1 MiB windows. At power-on the comparison selects pages
0,1,2,3. Each nibble of 05800008 selects one page, least significant
nibble for the lowest window. A byte write changes two selectors. The
reference leaves invalid selections unchanged. Sample changes must be
visible at fetch time, including header and CPU diagnostic reads
[D:244–260,287,293–299,505–512].

Both Lode Runner revisions have one 8 MiB sample member. D:33–47,737–765
reports a passing graphics check and a failed sample check (05A5 versus
0BB0). Log the sequence of bank writes and read addresses before attributing
this to a bad image. Compare the two-chip Mahjong population and 4 MiB
quiz control case [U-6523](../../unknowns/U-6523-ps4-samples.md).

## 6. Media and revisions

**Media observation, 2027-01-01.** Compared decompressed member lengths
and SHA-1 against active declarations in S:926–1376 and D:583–783.
Searched each merged parent by digest including nested clone members.
All declared members matched for all 24 sets, including the ignored
tails in the full BM1045 input lengths. Matching a substituted bad dump
does not validate the original device. This is a layout check, with no
playability claim.

The program column identifies each revision by SHA-1 prefixes of the
**whole input members** for lanes +0 and +2, in that order. Paired sets
have one pair each in set order. Use full digests for loading.

MiB below. D is separate data, G is populated graphics by logical interval
(start inclusive, end exclusive), A is populated audio. The last column
gives the EEPROM member SHA-1 prefix **before** normalization or a dash
for no seed. JP profiles and controls follow in §7. V means the driver
specifies ROT270. All remaining sets use ROT0 [S:1402–1422, D:786–793].

| PCB and set | Program lanes | D | G | A | Seed and revision evidence |
|---|---|---:|---|---:|---|
| PS3-V1 soldivid, soldividk | a011e6f310 / 343f00a81c<br>d560286972 / a96ca55e66 | — | 32–56 | 4 | —. Different program pairs, Korea fixed on clone [S:673–681,926–961] |
| PS3-V1 s1945ii V | 74f810a1c3 / 82ba7b93bd | — | 0–32 | 4 | c5f4b05a94 [S:962–983] |
| PS3-V1 daraku | 8df464ce3f / ee6b5606fa | 1 | 0–52 | 4 | fcd32b936e [S:984–1013] |
| PS3-V1 sbomber, sbombera V | c6ccb7c97c / 0a31a5d557<br>cbf4f2e191 / d7a6fc957e | — | 0–40 | 4 | c5f4b05a94. B and original, version visible in Japan [S:1014–1063] |
| PS5 gunbird2, gunbird2a V | c640de1ab5 / cf197796d6<br>8827e9ebfe / 4e19b12bd5 | ½ | 0–56 | 4 | c5f4b05a94. Both program lanes and data differ. Korean provenance of set 2, fewer voice cues, jumpers still active [S:1064–1124] |
| PS5 s1945iii V | 718a176bd4 / 67b3bcabd7 | ½ | 0–56 | 4 | d7c6621059. Japanese title Strikers 1999 [S:1125–1147,1413] |
| BM1045 s1945iiibl V | e813f9ee7f / fa51dbcbba | ½ | 0–56 borrowed | 4 borrowed | d7c6621059 [S:1148–1173] |
| SK000420 s1945iiibla V | 3b52690c45 / 4512528764 | ½ | 0–56 | 4 | d7c6621059. Two GAL records [S:1174–1200] |
| PS5V2 dragnblz V | e5d0554364 / 2b2830e7fa | — | 4–44 | 2 | 673cf974fd, swap pairs [S:1204–1236] |
| PS5V2 gnbarich V | ab66c4f519 / 3db29fcf17 | — | 24–40 | 2 | ad9d724327 [S:1238–1278] |
| PS5V2 mjgtaste | f3862ffdb8 / 4c909db9c9 | — | 4–20 | 4 | ce26a82d76, swap pairs [S:1280–1312] |
| PS5V2 tgm2, tgm2p | c58346c575 / 0ee5b9f74b<br>783e8413b1 / 3f7e817564 | — | 12–44 | 4 | d17d2739c9 and e6cda4d6f4. Plus changes program and seed [S:1314–1376] |
| PS4 hotgmck | 6ea7bd18bc / bb4f57a6ad | 2 | 0–32 | 8 | — [D:583–604] |
| PS4 hgkairak | b63d02fc15 / 1be7793b1f | 1 | 0–48 | 8 | — [D:605–629] |
| PS4 hotgmck3 | 7363c28673 / 160dfac940 | 1 | 0–64 | 8 | — [D:630–659] |
| PS4 hotgm4ev | 8d825448e4 / 1912a2d231 | 4 | 0–64 | 8 | —. 128 MiB graphics allocation [D:660–689] |
| PS4 hotgmcki | 674c2b8814 / 5d677dede4 | 2 | 32 mirrored into 64 | 8 | — [D:690–736] |
| PS4 loderndf, loderndfa | 48a329cfdf / c3d3a50514<br>05dd787704 / c509c3ad9c | — | 0–32 | 8 | —. B and A change the program pair [D:737–766] |
| PS4 hotdebut | 615cc1fd99 / f62c487a72 | — | 0–24 | 4 | — [D:767–783] |

Program pairs supply alternate 16-bit halves of each big-endian long.
Swap bytes within each input word. Each original lane supplies 512 KiB.
Use a contiguous word-swapped auxiliary image. Graphics use two halfword
lanes without the byte exchange except **both Sol Divide sets**, which swap
each graphics word too. Preserve holes and region ends. PS5V2 graphics span
44 MiB or 48 MiB for TGM2. Integral repeats each interleaved 4 MiB block
in the following 4 MiB. Keep the 4 Ever data image intact even though only
2 MiB fits the mapped window. The physical decode, unfilled holes and
possible mirrors remain U-6505 [S:926–961,1204–1376, D:270–271,660–731].

### Protection and timing traps

No separate program decryptor, key ROM or challenge device is established
for the original CPU maps. MAME starts the ordinary CPU with direct memory
regions [S:537–579,1378–1397, D:268–291,514–536,786–793]. This leaves
software checks, cabinet settings and board logic to distinguish.

* S:61–74,716–762 reports boot diagnostics, EEPROM initialization on
  some games and a Dragon Blaze EEPROM check. The two descriptions disagree
  on the debug level for Dragon Blaze. Compare valid, absent and altered
  seed images on sacrificial copies. Preserve the player's settings.
  No unconditional success response or invented region patch
  [U-6530](../../unknowns/U-6530-psikyo-settings.md).
* Gunbarich and G-Taste reuse Dragon Blaze PCBs. The reference omits
  leftover graphics devices from the set and reports that self-test
  covers replacements [S:1238–1312]. **Media observation.** G-Taste
  ce26a82d76 has distinct first and last 16-byte blocks and a nonuniform
  middle. F:1553–1577 synthesizes the same short record at both ends.
  These are different initial states. Use the verified whole seed.
  G-Taste's undumped part is reported on the input adapter (§7).
* Both conversions relocate zoom to 04003000–040031FF, IRQ control to
  04053FDC and video registers to 04053FE0–04053FFF. Remove the old
  IRQ/register decode. BM1045 drops 04050000 zoom, maps 2 MiB at zero
  and selects auxiliary data at image offset 200000. Three 2 MiB members
  contribute 1, 1 and ½ MiB. Verify the complete files before ignoring
  their tails [S:581–605,1148–1157]. **Media observation.** Interleaving
  e813f9ee and fa51dbcb puts the first 512 KiB of 457f6f95 at offset
  100000 exactly, comparing both before word swap. That slice differs
  from parent data 420a3d7f and SK data 9af39abe. SK retains the normal
  program extent, adds RAM at 04030000–040301FF for POST and inherits
  the original zoom mapping as well in S:595–605.
* BM1045 is reported with HD6417098 and two MAX II devices. Its graphics
  and audio stand in for undumped parts. SK reports matching original
  graphics and samples. S:904–922,1148–1200 calls the sound part
  YMF268-F on the conversions but uses the YMF278B model. Do not equate
  that marking to a YMF262 or assume normal PCM wiring. Both are flagged
  nonworking with debugger-sensitive sprite visibility [S:1414–1415,
  U-6531](../../unknowns/U-6531-psikyo-conversions.md).
* FBNeo recognizes repeated long reads at work RAM offsets 0000C
  (early boards), 4000C (Gunbird 2) and 6000C (later games). Two TGM
  candidates are explicitly excluded because logic runs there. These
  are trace points only [F:511–546,725–732,883–905,990–993,1074–1076,
  1142–1145,1246–1249,1342–1346,1438–1442,1510–1514,1582–1584,
  1662–1667,1716–1720]. Interrupt masks, DIVU/FRT, DMA writes, serial
  busy, sound and video deadlines all matter. No safe skip interval
  follows from a PC match [U-6506](../../unknowns/U-6506-psikyo-polls.md).

## 7. EEPROM and cabinet harnesses

**Serial.** Use 256 × 8. At the serial write address (see §2) bits 7, 6
and 5 drive CS, clock and DI. Read DO active high on bit 4 of that byte,
i.e. bit 28 of the region long on PS3/5 and bit 20 on PS4. The comparison
uses a zero-filled default when no seed exists. The 93C56 ×8 command takes
a start one, two opcode bits and **nine** address clocks, MSB first. Only
eight bits index a byte. For special opcode 00 the first two field bits
select disable, write all, erase all or enable. Ordinary opcodes 01, 10,
11 write, read and erase. Keep CS changes distinct from clock edges and
DO polls. Record pending program time as well as storage. Sequential
reads, actual timings and factory organization need
[U-6532](../../unknowns/U-6532-psikyo-serial.md).
[S:357–365,519–524,656–661,858, D:155–163,273–274,318–320,536,
EE:388–427,623–658,1082–1100,1121, F:625–636]

**Single-screen.** Read active-low controls at I. Low byte bits 0/1
are coins, 4 service, 5 momentary test and 6 tilt/debug (normally high).
P1 occupies the highest byte and P2 the next. From bit 7 down each byte
is up, down, right, left, buttons 1, 2, 3 and start. Daraku moves button
3 and adds 4 on bits 15/14 for P1 and 11/10 for P2. Strikers II and Space
Bomber have two buttons. Gunbarich is described as one despite inheriting
the full port. TGM uses four-way sticks. G-Taste has a one-player,
one-button joystick option [S:608–655,683–714,752–811].

| Region byte at I+4, low bits | Software interpretation |
|---|---|
| Sol Divide, Strikers II, Daraku, both Space Bomber revisions | 0 Japan, 1 World. Korean Sol Divide ignores the choice [S:649–714] |
| Gunbird 2, both sets | 0 Japan, 1 International A, 2 B [S:716–726,1087–1102] |
| Strikers III family, Dragon Blaze, Gunbarich | 0 Japan, 2 A, 1 B [S:728–762,1413–1421] |
| TGM2 pair and G-Taste | No exposed region setting. TGM reportedly reads and discards it [S:764–782,834–840] |

The PCB notes give Japan with all pads closed and identify a different
export pad on each revision [S:177–178,242–243,304–305]. Separate
hardwired pads, the diagnostic switch, momentary test and persistent
operator settings. No conventional coinage/lives DIP bank appears in
these port declarations.

**G-Taste panel.** An SK-G001 adapter reportedly has an unidentified
controller marked TMIBOD 4. In the high halfword a key pulls down one
row and one column simultaneously. A–D, E–H, I–L and M/N/Chi/Pon use
row bits 15,14,12,13 respectively, with columns 7,6,4,5. Kan/Reach/Ron
use row 11 and the first three columns. Start uses row 10 and column 7.
The reference reports only one of several simultaneous keys. That priority
is unproven [S:395–516,806–832,
U-6533](../../unknowns/U-6533-psikyo-panels.md).

**PS4.** I and I+4 provide the two pairs of players. For Lode Runner
and Hot Debut the low byte of I has four coin contacts in bits 0–3,
service 1, test, debug and service 2 above them. P1 and P3 use the high
byte of their respective longs, P2 and P4 the next byte.
From bit 0 up, Lode Runner has up/down/left/right, three buttons and
start. The third can retry. Hot Debut has four answers at bits 0–3
and start at 7. Comments give players 1 and 2 with coins 1 and 2 to
screen 1, which is head 0 and called the left one, and the others to
screen 2 [D:534–557,
U-6534](../../unknowns/U-6534-psikyo-two-screens.md). Lode Runner JP4 bits 17:16 at V+3FE0 select Japan (0,
version shown) or World (1). The other six sets expose DO alone there
[D:307–335,337–497,786–793].

For the five Mahjong sets both low bytes report the same system lines,
using coin bits 0 and 2. A panel occupies the top byte of each long.
Select rows with ones in bits 0–3 of 0580000A. Active-low returns combine
by AND. With no row selected the result is FF. Bits 0–5 in successive rows represent A/E/I/M/Kan/Start,
B/F/J/N/Reach, C/G/K/Chi/Ron and D/H/L/Pon, with unused bits high.
Test simultaneous input on the two panels independently
[D:170–181,262–264,307–335, J:406–440,473–511, U-6533].

### Service comparisons

On disposable settings, try P1 button 1 with test at reset on the early
four games. Daraku also has a button 1 ROM check that omits sound. The
reported later checks use P1 Start and may depend on the debug line.
On PS4, compare both Start contacts together for 4 Ever and Integral
against P1 Start and debug for the quiz and Lode Runner. Log switch
levels, seed hash before and after, diagnostic outcome and any reset.
The descriptions of active debug levels conflict, so test both polarities
[S:61–74,701–762, D:42–47,345–348,429–432, U-6530].

## References

All MAME paths below are relative to [mamedev/mame, tag mame0289](https://github.com/mamedev/mame/tree/mame0289).
The ranges in the text and the ledger refer to this revision.

| Key | File |
|---|---|
| S, V, Hdr | [src/mame/psikyo/psikyosh.cpp](https://github.com/mamedev/mame/blob/mame0289/src/mame/psikyo/psikyosh.cpp), [psikyosh_v.cpp](https://github.com/mamedev/mame/blob/mame0289/src/mame/psikyo/psikyosh_v.cpp), [psikyosh.h](https://github.com/mamedev/mame/blob/mame0289/src/mame/psikyo/psikyosh.h) |
| D, W | [src/mame/psikyo/psikyo4.cpp](https://github.com/mamedev/mame/blob/mame0289/src/mame/psikyo/psikyo4.cpp), [psikyo4_v.cpp](https://github.com/mamedev/mame/blob/mame0289/src/mame/psikyo/psikyo4_v.cpp) |
| P, J, EE | `src/mame/psikyo/psikyo.cpp`, `src/mame/shared/mahjong.cpp`, `src/devices/machine/eepromser.cpp` |
| O, OH, FM | [3rdparty/ymfm/src/](https://github.com/mamedev/mame/tree/mame0289/3rdparty/ymfm/src) `ymfm_opl.cpp`, `ymfm_opl.h`, `ymfm_fm.ipp` |
| A, WH | Same directory, `ymfm_pcm.cpp`, `ymfm_pcm.h` |
| F, R | [FinalBurn Neo ad2c73f323bf60efbf700d5e072955e0cbeeb726](https://github.com/finalburnneo/FBNeo/tree/ad2c73f323bf60efbf700d5e072955e0cbeeb726/src/burn/drv/psikyo), `src/burn/drv/psikyo/d_psikyosh.cpp`, `psikyosh_render.cpp` |
| B, E, M, Y | [openMSX 23a88c296ce52a38b14b7f492475572dfede7663](https://github.com/openMSX/openMSX/tree/23a88c296ce52a38b14b7f492475572dfede7663/src/sound), `src/sound/YMF278B.cc`, `EmuTimer.cc`, `YMF278.cc`, `YMF262.cc` |
| H | Hitachi, [SH7604 Hardware Manual, ADE-602-085C rev. 4.0](https://antime.kapsi.fi/sega/files/sh7604.pdf), sections as cited via T:26–32,214–216 |
| T, K | TopEmu 9b371547356a4de3d4d42d10c105a4524acd1b96, [crates/top-sh7604/src/lib.rs](../../../crates/top-sh7604/src/lib.rs) and [cache.rs](../../../crates/top-sh7604/src/cache.rs) |
