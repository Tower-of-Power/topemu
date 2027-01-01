<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System II (CPS-2) hardware research

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps2`
- Board: proposed `crates/top-arcade-cps2`
- Shared sound: CP System Dash and CPS-2, proposed `top-qsound` and `top-dsp16`
- Unknown range: U-5640..U-5679
- Scope: production two-board cabinets, with separate notes on single PCB,
  development switches, special panels and Tournament Battle.
- Recommendation: use `ssf2` for the first layout and raster tests, `sfa` for the
  second register window and `progear` for byte-wide graphics lanes.
  See the [implementation plan](plan.md).

## Library and hardware boundary

**Product decision** [ADR-0075](../../adr/0075-arcade-family.md) §§1–3. One
**Arcade** entry selects a board and an exact set. Rotation, input harness,
optional peripherals and media belong to that selection. Share QSound with
the [CPS-1 and Changer plan](../cps1/plan.md) without moving `wofch` into Arcade.
No compatibility claim follows from identifying a set.

## Confidence and scope of evidence

Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md), **Documented** means
`single-source` unless marked `official`. **Verified on hardware** is a published
board observation (`hw-measured`), limited to the named signals.
**Cross-checked** means the cited models agree on that point. Where independent
provenance is uncertain retain `single-source` confidence. **Unknown** refers
to the ledger in §10. Labels cover the following paragraph, list or table.
Bracketed letters give [sources](#references) with line numbers. Addresses,
offsets, bit masks and register values are hexadecimal. Sizes, bit numbers,
clocks and counts are decimal unless prefixed with `0x`.

This is a source review. No hardware capture, program execution or audio comparison
was performed. Use the pinned MAME model as the provisional comparison for the
standard stack. Record differences with JTCORES explicitly. The MAME high-level and
low-level sound models share evidence and count as one source.

## 1. Board stack and security boundary

**Documented** [D 17–31, 41–59, 64–70, 103–146, 12796]. The A-board has the
16-bit main bus, RAM, video logic, Z80-compatible audio CPU, QSound, JAMMA edge
and 34-pin expansion connector. The B-board adds program, graphics, audio media
and display logic. Four connectors join them. Case colour identifies a market
and mechanical compatibility class. Use an explicit revision for the single PCB
`mvscjsing`. A Kabuki package on the sound side can run as an ordinary Z80 here.

**Documented** [D 41–59, 1816–1828, 8664–8665, 11051–11059, 12865].
Battery-retained security state belongs to the protected main program. Instruction
fetches and data reads have distinct views. Operator EEPROM, audio program and
QSound firmware are separate resources. The catalogue's 20-byte key member is
that state. The header of the
[cipher module](../../../crates/top-arcade-cps2/src/cipher.rs) specifies its
fields, the cipher and the address range.
An explicitly unprotected program and a modified Phoenix release such as `ssf2ud`
need distinct identities. The latter can have different address decoding.
Never infer either profile from a missing key or treat one as a replacement
for its parent. Keep the configuration of real games out of fixtures, traces
and states.

## 2. Clocks, raster and interrupts

**Verified on hardware** as reported for 93646A-6 [D 64–66, 129–144]. The Z80
interrupt frequency was observed near 250 Hz (249.932–250.070 Hz) and the
DL-1425 clock input at 60 MHz. **Documented** [H 39–47], [D 133–145, 1816–1855],
[Q 48–54], [F 17–21]. The right column is arithmetic on nominal frequencies.

| Domain | Input and divider | Per 64 µs line |
|---|---|---|
| DL-1625, 68000 | 16 MHz | 1,024 clocks before waits |
| Z80 | 8 MHz | 512 clocks |
| CPS video | 16 MHz / 2 | 512 dots |
| DL-1425, WE DSP16A | 60 MHz / 2 | 1,920 machine cycles |
| Stereo frame | 60 MHz / 2 / 1,248 | 20/13 pairs |
| Z80 INT | 8 MHz / 32,000 | One request per 62½ lines |

**Documented** [H 39–47], [D 129–130, 1837–1847]. Visible x = 64..447,
y = 16..239 gives **384 × 224**. Lines 240..261 and 0..15 are blank.
134,144 dots take 16.768 ms. Use **15,625/262 = 59.637404580… Hz** before
cabinet rotation. The board note gives 59.6388 Hz and an inconsistent horizontal
frequency. Keep the integer geometry pending a simultaneous sync capture (U-5640).

**Documented** [C 368–420, 14854–14862], [V 307–315, 2187–2228],
[D 1819–1826, 1839–1843]. The two level inputs can be asserted together.

1. At line zero load both 9-bit vertical counters from B+10 and B+12
   (initial reload 1FF). On each other line decrement modulo 512. Test for
   zero after either operation. D15 on a write copies the new low nine bits
   into the live counter immediately. Reads give the live count.
2. Either match schedules level 4 after twice the value of B+0E bits 8..1
   in dots. Sample the horizontal reload at line start. Read back the remaining
   dot pairs modulo 256 in bits 8..1 and the stored bit 0. Two matches on
   one line produce one request. A reload of 10 with horizontal word 0006
   targets dot 6 of line 16.
3. At line 240 request level 2 and capture OBJ (§6). Both asserted encode
   level 6. A real CPU-space acknowledge at FFFFF2..FFFFFF uses VPA timing,
   returns the level's autovector and clears both lines. A debugger peek or
   ordinary work RAM read at the same address clears neither.
4. Commit already displayed pixels before a raster change. [C] renders through
   the current line on IRQ. Exact latch edges relative to writes and interrupt
   acknowledge remain **Unknown** (U-5650).

## 3. Bus maps and waits

**Documented** [D 641–646, 1339–1371, 1809–1835, 1857–1864],
[C 405–420, 444–453, 466–477, 683–692]. These inclusive ranges cover the
standard production map and identified options. Even bytes are D15..8, odd
bytes D7..0. Word addresses cover both lanes unless qualified. Unlisted cycles
have no assigned device here. Power-up values, aliases and hole reads are
**Unknown** (U-5641).

| 68000 | Access | Device |
|---|---|---|
| 000000..3FFFFF | R | Program aperture, population by set |
| 400000..40000B | R/W | Six OBJ output words (§6), readback provisional |
| 618000..619FFF | R/W | 4 KiB QSound shared A, one byte per word on low lane, high reads FF |
| 620000, 620008, 620020 | R/W, W, R/W | Tournament data, routing, status/control (§4) |
| 660000..663FFF | R/W | 16 KiB adapter RAM advertised by 804030 D14 low |
| 664000..664001 | R/W | Extra word in the model, function unresolved (U-5671) |
| 700000..701FFF | W | Selected OBJ bank, display source |
| 708000..70FFFF | R/W | Other OBJ bank, 8 KiB repeated four times |
| 800100..80013F, 800140..80017F | W, R/W | Aliases of CPS-A and CPS-B, used by `sfa` |
| 804000, 804010, 804020 | R | Primary, auxiliary and system inputs |
| 804030 | R | Digital volume and adapter flags |
| 804040 | W | EEPROM, meters, lockouts, sound reset and dial selection |
| 8040A0 | W | Startup strobe ignored in [D], purpose unresolved |
| 8040B0..8040B2 | R | Three byte-wide development switch banks |
| 8040E0 | W | Low byte bit 0 exchanges OBJ banks |
| 804100..80413F, 804140..80417F | W, R/W | CPS-A and CPS-B respectively (§5) |
| 900000..92FFFF | R/W | 192 KiB GFX RAM |
| FF0000..FFFFFF | R/W | 64 KiB work RAM |

| Z80 memory | Access | Device |
|---|---|---|
| 0000..7FFF | R | Fixed program |
| 8000..BFFF | R | 16 KiB bank, staging byte `0x10000 + bank × 0x4000` |
| C000..CFFF | R/W | Shared A, C000 ↔ 618001 and CFFF ↔ 619FFF |
| D000, D001 | W | QSound data high then low |
| D002 | W | Eight-bit destination, submits the staged word |
| D003 | W | Program bank number in D3..0 |
| D007 | R | Ready 80, busy 00 |
| D004..D006, D008..EFFF | — | No assigned device |
| F000..FFFF | R/W | 4 KiB RAM B, no standard CPS-2 main CPU window |

**Documented** [D 641–642, 1809–1831, 8650–8652, 9272–9275], [C 466–477,
683–692]. All sound ports are memory cycles. The staging region spans 16 bank
positions. `ssf2` supplies six and `ssf2t` fourteen. Unfilled positions inside
that region need a distinct test from an out-of-range region access (U-5641).
INT is periodic and held for acknowledge. A shared write does not imply NMI.

**Documented divergence** [D 10953–10968], [J 190–201, 350–401], [W 4–34],
[B sheet 5]. MAME scales execution to 73.75% (11.8 MHz equivalent) to compensate
for missing waits. JTCORES delays external acknowledge across clock edges
after address strobe for high address nibbles 0..4 and 8..F, and separately
waits for the sound bus grant. Its FPGA memory readiness is implementation
specific. The traced controller includes refresh and bus control. None of these
establishes a constant stall for every instruction. Keep 16 MHz, account for
waits per transaction and distinguish elapsed clocks from useful cycles.
**Unknown** (U-5640) is the cycle cost per target and phase.

## 4. Controls, EEPROM and expansion

**Cross-checked** [D 1422–1476, 1572–1654, 1694–1706], [J 240–254, 262–281].
Switches pull low. Release unused player contacts. Read EEPROM DO directly.

| Port | Bit positions in ascending order |
|---|---|
| 804000 | P1 low byte, P2 high. Each has right, left, down, up and actions 1..4. |
| 804010 | Same layout for P3 and P4 where present |
| 804020 | 0 DO, 1 momentary test, 2 service credit, 3..7 unassigned, 8..11 starts, 12..15 coins |
| Six-button harness | Drop action 4 from both primary bytes. P1 actions 4..6 use 804010 bits 0..2. P2 actions 4..5 use bits 4..5 there and action 6 uses **804020 bit 14**. |

**Documented** [D 1134–1202, 1459–1476, 1835], [J 240–254]. At 804040,
D0/D1 drive meters 1/2, D3 low holds Z80 reset, D4..7 low lock slots 1..4.
Count meter assertions once. The reference reverses lockout polarity for
`mmatrix` (U-5670). On the upper lane D12 = DI, D13 = SK, D14 = CS, active high.
A byte write must leave the opposite lane's pins unchanged.

**Documented** [D 115–116, 265, 371, 409, 541, 1835], [E 27–76, 186–187].
Expose one 64 × 16 Microwire 93C46 (128 bytes) on these pins. With CS asserted,
clock a start one, two opcode bits and six address bits MSB first. READ (10
binary) returns a dummy zero then 16 bits. WRITE (01) consumes 16 bits and
ERASE (11) selects one word. For opcode 00 the two leading address bits 11,
00, 01 and 10 select EWEN, EWDS, WRAL and ERAL respectively. Power up write
disabled. Busy drives DO low when polled. Repeated DO reads do not clock the
chip. This protocol follows the generic part description. The PCB notes
identify multiple sites and different populations. Exact part timing, sequential
read and other site functions remain **Unknown** (U-5642).

### Panel variants

**Documented** [D 1147–1179, 1258–1329, 1656–1671, 1717–1742, 1784–1800,
10971–10981, 11034–11045, 12813, 12838–12842], [J 245–249, 283–291].

- `pzloop2` uses D1 of 804040 instead of meter 2. Low selects two eight-bit
  rotary counts at 804000, high selects switches.
- `ecofghtr` uses 804010 bit 4 low for spinner configuration. With it active,
  804040 D8 high returns each 12-bit count's low byte. Low selects switches
  with bits 5 and 13 reporting direction from the preceding count sample.
  The reference tracks wrap. Preserve both previous counts across restore.
- For mahjong-themed `jyangoku` the reference assigns one stick and two
  actions. `choko` has one stick, three actions and two coin slots. No scanned
  mahjong keyboard is established for either. Physical options and dial
  sampling remain **Unknown** (U-5670).

### Volume and link

**Documented** [D 110–123, 1211–1249, 1344–1356, 10891–10899, 10983–10990,
12581, 12796]. In the reference, start at 39 and sample volume up/down every
100 ms. Clamp to 0..39 and apply the same linear fraction of full gain to both
outputs. Read 804030 as a contact pattern. From minimum to maximum, each five
steps move one asserted bit from D12 down to D5. Within each group a second
bit walks from D4 down to D0. Bits 15..13 stay high on this normal path.
At minimum D12 and D4 give F010. At maximum D5 and D0 give E021.
The single PCB profile returns D000 with adjustment
disabled. Physical attenuation and repeat rate remain **Unknown** (U-5661).

**Documented** [D 1239–1248, 1344–1345, 1364–1371], [L 5–48, 566–599,
628–658, 707–720]. D15 low advertises the link, D14 low extra RAM. The enabled
`ssf2tb` adapter reports 2021. MAME maps the RAM even when unadvertised.
The µPD71051C uses the low lane, asynchronous 8N1 with a ×16 clock. Read
620020 bits 0..2 for transmit ready, receive ready and transmit empty. Reading
the low data byte consumes receive ready. Write mode then commands at 620020.
620008 D4 halves the rate. D1..0 select disconnected, IN with forwarding,
OUT only or IN only in that order. Chain OUT to IN with loopback at the end.
The physical RAM select and serial timing need measurement (U-5671).

## 5. CPS-A, CPS-B and GFX RAM

**Documented** [V 498, 2018–2020, 2040–2057, 2119–2153, 2160–2228,
2338–2360, 2542–2569, 3044–3079], [D 1044–1104]. Use the default CPS-B-21
layout. Offsets below are relative to 804100 (A) or 804140 (B) and work at
the aliases in §3. Combine byte writes into their selected word. In [V]
unassigned B reads return FFFF.

| Offset | Function |
|---|---|
| A+00 | Legacy OBJ base. CPS-2 takes the displayed list from §6. |
| A+02, 04, 06 | Scroll 1, 2, 3 map bases, 0x4000 alignment |
| A+08 | RowScroll base, 0x800 alignment |
| A+0A | Palette source and transfer request, 0x400 alignment |
| A+0C/0E, 10/12, 14/16 | X/Y scroll pairs in pixels |
| A+18/1A, 1C/1E | Legacy star offsets. No star source in the target layouts. |
| A+20 | Starting word of the RowScroll table |
| A+22 | D15 screen flip, D0 line scroll, D2/D3 additional Scroll 2/3 gates |
| B+00/02, 04/06 | Write unsigned factors, read low/high halves of the product |
| B+0E, 10, 12 | Horizontal delay and two vertical counters (§2) |
| B+26 | D1..3 enable Scroll 1..3. D7..6, 9..8, 11..10, 13..12 give order from back to front. |
| B+28..2E | Four legacy group masks. CPS-2 uses the scroll pass and §6 priority comparator. |
| B+30 | Palette page mask D0..5 |
| B+32 | FFFF identification response in [V] |

**Documented** [V 2119–2133, 2460–2538, 3058–3079]. Base words count
256-byte units. Align down then keep 18 address bits. Guard the unbacked
quarter (U-5641). A map is 64 × 64 entries of code then attribute. In each
256-pixel-high band, store columns left to right and entries top to bottom.
Scroll 1, 2 and 3 use 8, 16 and 32 pixel squares respectively. Wrap to the
map dimensions. Scroll 3 masks the code to 14 bits. Attribute bits 4..0
select a palette, 5 and 6 flip X and Y, 8..7 select the legacy mask group.

For unflipped raster line y, line scroll adds the word at index
`(y + start) mod 1024` to Scroll 2 X. The displayed map row is
`(y + Scroll2Y) mod 1024`. For y = 16, start = 03F0 and Scroll2Y = 3,
use entry zero for map row 19. Scroll 1 and 3 retain their own X.

### Graphics addressing

**Documented** [D 773–801, 1816–1847], [C 3862–3911], [R 20–27, 295–314],
[V 1594–1605, 2410–2450, 2478–2538]. After the lane assembly in §9, consider
each 2 MiB separately as 262,144 eight-byte fetches. The decoded first half
consists of the even-numbered fetches in order, the second of the odd ones.
For example, decoded indices 0, 1, 131072 and 131073 read input indices
0, 2, 1 and 3. Preserve byte order within each fetch. This is a derived view
of the immutable graphics region.

| Consumer | Byte origin in decoded view | Bytes per code | Bytes per row |
|---|---|---|---|
| OBJ | 000000 | 128 | 8 |
| Scroll 1 | 800000 | 64 | 8 |
| Scroll 2 | 800000 | 128 | 8 |
| Scroll 3 | 800000 | 512 | 16 |

Each four-byte group describes eight pens. Bytes in increasing address order
supply bits 0 through 3, high bit first across the row. Scroll 1 uses the first
group in an even map column and the second in an odd one. The other sizes use
all groups left to right. Pen 15 is transparent. The reference's linear OBJ
and fixed scroll banking replace the CPS-1 per-set PAL choices. Out-of-population
address selection remains **Unknown** (U-5641).

### Palette transfer

**Documented** [V 2141–2151, 2564–2569, 2641–2680, 3081–3103],
[D 1844–1847]. Six pages of 512 words give 3,072 entries. Each page contains
32 palettes of 16 pens. Pages 0..3 serve OBJ and Scroll 1..3. Retain the last
two legacy pages. Write A+0A to copy selected pages from GFX RAM. Skip leading
disabled pages without advancing the source. After the first selected page,
each page consumes 1 KiB of address space. Thus mask 0A writes page 1 from
base and page 3 from base + 0800. Disabled pages retain their previous words.
Editing the source alone leaves the display unchanged.

The word's nibbles are intensity, red, green, blue from high to low. Expand
each component by repeating the nibble, then scale from one third at intensity
zero to unity at 15, rounding down. The CPS-2 backdrop is black even if pen
BFF is bright. Immediate transfer and the intensity curve are provisional
(U-5650, U-5652).

## 6. OBJ and composition

**Documented** [D 765–770, 804–899, 1107–1125, 1346–1347, 1840–1843],
[V 431–434], [J 120–122, 190–201, 254–258]. Two 8 KiB banks are CPU-visible
through asymmetric windows. With 8040E0 D0 clear, 700000 writes bank A and
708000 reads/writes bank B. Setting it exchanges their roles. At entry to
vertical blank the reference captures the bank behind **700000** for the
next display. A later swap changes CPU access without modifying captured data.
Keep this display copy separate in states.

| Output word | Comparison behaviour |
|---|---|
| 400000 | Retain. A reported PCB check [V] found that writing 7080 did not move the display source. [J] uses part of this word in CPU decode. |
| 400002, 400006 | Retain, function **Unknown** (U-5651) |
| 400004 | Scroll 1, 2, 3 thresholds in D7..4, D11..8, D15..12. Low nibble unused in this comparison. |
| 400008, 40000A | X and Y offsets. 0040 and 0010 cancel the normal origin adjustment. |

### Records

**Cross-checked** [D 877–953, 1031–1040], [S 83–92, 130–160]. Read X, Y,
code, attribute as four consecutive words. Stop before a record with Y bit
15 set **or** attribute high byte FF. Test the marker before expanding a block.
One bank holds at most 1,024 records.

- X bits 9..0 give position, 15..13 give priority 0..7. Y bits 9..0 give
  position and 14..13 supply code bits 17..16. OBJ uses 16 × 16 cells.
- Attribute bits 4..0 select palette, 5/6 flip X/Y, 11..8 and 15..12 are
  width and height minus one. Add (64, 16) to the origin and subtract the
  output offsets unless attribute bit 7 is set. Wrap cell origins at 1024.
- **Documented** [D 900–918, 946–1039], [S 83–92, 153–160]. Rows advance
  16 codes. Reverse cell order and pixels on each flipped axis. In MAME only
  the unflipped case wraps horizontal addition within the low code nibble.
  JTCORES keeps it within the nibble even when flipped. Test two columns
  starting at 002F with all flips (U-5651). Screen flip reflects a cell about
  `(512 − 16 − x, 256 − 16 − y)` and reverses both flips. A cell at
  (64, 16) moves to (432, 224), the opposite visible corner.

### Priority

**Cross-checked** [D 1044–1104], [M 25–66], [V 2542–2558, 2976–3004].
For ordinary permutations discard selector 0 from B+26 and keep the three
scrolls in order. Apply enable bits and transparency first. Compare the
object against the **frontmost opaque scroll's** threshold, indexed by
scroll identity. An object needs strictly greater priority. Priority zero
loses even over the empty backdrop. Example: a rear Scroll 1 at threshold 6
behind opaque Scroll 2 at threshold 2 cannot hide a priority 3 object. If
Scroll 2 becomes transparent, Scroll 1 wins. The CPS-1 high-pen pass would
give the wrong result here.

**Documented divergence** [D 931–940, 1107–1125], [R 910–937], [P 64–74],
[M 42–66]. MAME considers later records first. A nontransparent OBJ pen
claims that pixel even if the scroll hides it, so an earlier object cannot
show through. MAME uses all four threshold bits and resamples on screen update.
JTCORES compares three bits and latches at blank. Check threshold 8, writes
during display, overlapping records and maximum line load (U-5650, U-5651).

## 7. Z80 and Capcom QSound

**Documented** [D 110–116, 123, 133–141, 1827–1854], [Q 10–54, 147–178,
196–213, 247–253, 278–322, 337–395], [T 104, 2086–2117]. The Z80 interprets
shared memory. The DL-1425 (AT&T WE DSP16A) executes its own internal program
with 2,048 words of data RAM. The earlier DSP16 lacks the required data RAM
and concurrent external sample access. Keep the command bus, sample bus and
serial DAC stream separate.

1. D000 and D001 replace their respective halves of a staging word. D002
   submits the eight-bit address and word, drops ready and asserts DSP INT.
   The address is consumed before the word through latent parallel reads.
   [Q] releases INT and schedules ready on address consumption. Preserve the
   submitted pair while staging the next. There is no established command FIFO.
   The program services at most one external command per stereo interval.
2. A parallel write supplies a 16-bit sample offset. An external read uses
   the previous bank and selects the next bank for the following read. Prime
   before expecting a new bank. For CPS-2 the executable model places the
   sample byte in D15..8 with zeros below, despite the earlier duplication
   hypothesis in [Q 44–46]. [A 283–289] also uses zero fill. Bank pins,
   busy writes and the reset handshake remain **Unknown** (U-5660).
3. The serial port shifts 16-bit words at 5 MHz with an intervening empty
   frame. Recover separate channels for the TDA1543 DAC. At 1,248 DSP cycles
   per pair the rate is **312,500/13 Hz**, about 24,038.46 Hz. Preserve this
   fraction through resampling. The TC9185P attenuator and cabinet path are
   outside the DSP. Word select, analogue gain and mono routing need a trace
   (U-5661).

### What the command addresses mean

**Documented** [Q 67–91], [A 236–281, 386–445, 494–579]. These are meanings
assigned by the firmware model. The device interface itself accepts a word
address. Treat the following as trace annotations and test stimuli.

| Address | Interpretation |
|---|---|
| 00..7F | Sixteen groups of eight. Slot 0 sets the **next** PCM voice's bank, wrapping to voice 0. Slots 1..6 give position, 4.12 rate, phase, loop length, end and gain. Slot 7 unassigned. |
| 80..8F, BA..C9 | PCM spatial position and echo send respectively |
| 90..92, 93 | Three ADPCM positions, then echo feedback |
| CA..D5, D6..D8 | Three groups of start, end, bank and gain. Separate nonzero start strobes. |
| D9, DA..DD | Echo end and filter table selections |
| DE..E1, E2, E3 | Left wet/dry then right wet/dry delay, delay update, next processing state |
| E4..E7 | Component gains in the same channel order |

Each pair advances sixteen PCM voices. At the end address subtract the loop
length from the advanced position. One of three ADPCM voices advances each
interval, giving each about 8,012.82 updates/s. Echo feeds the left dry and
right wet paths. Position affects both paths. Filter mode changes the finite
impulse response and delays. A mono sum or sixteen independent PCM gains
would miss these effects.

### Low-level versus high-level emulation

**Documented comparison** [Q 24–65, 120–125, 247–253, 347–395],
[A 5–13, 35–48, 170–176, 217–230, 317–337, 386–419, 517–579].
Low-level emulation (LLE) runs the supplied device program. It exposes interrupt
service, instruction latency, bank changes and serial framing to comparison.
It requires a DSP16A core and sustained execution at 30 million machine cycles/s.
High-level emulation (HLE) can work at sample boundaries, but must reproduce
startup, fixed-point saturation, phase, per-mode filters, echo history, delays
and ready timing. The cited HLE also reads device tables. It starts busy while
the LLE glue resets ready. HLE is no evidence for a firmware-free profile.

**Exact model, M1.** Run the original, hash-verified QSound firmware on the
AT&T WE DSP16A in LLE. Keep that execution available as the reference for
both boards. Under the [fast-path policy](https://github.com/Tower-of-Power/topemu/pull/4575),
only derive native command handling after the exact model works. Name the
replaced code and guard, allow disabling the shortcut and fall back to LLE
whenever the guard fails. Never select by title. Compare the same timestamped
commands, ready polls, sample addresses, stereo pairs and resulting state.
A proved fast path preserves state and movie compatibility. Bind any
result-changing profile and its inputs into identity.

Missing original firmware is a separate case. Report the missing device.
Any future replacement firmware would be an explicit machine-altering option
under [HACKS.md](../../process/HACKS.md#what-is-not-a-hack). Register a
workaround for missing hardware knowledge as a hack. Neither qualifies as
the exact model or a fast path derived from it.

**Documented** [C 664–692, 4018–4045, 15134, 15143, 15148, 15184],
[D 52–59, 1339–1362]. Share the device with Dash `wof`, `dino`, `punisher`
and Changer `wofch`. Dash has two main-bus shared windows, a different audio
CPU profile and ×8 EEPROM. CPS-2 exposes A only and uses ×16. Dash's reference
interrupt period was borrowed from CPS-2. Keep that question in
[U-5620](../../unknowns/U-5620-cps1-audio.md).

## 8. Behaviour and quirks

These regression cases inherit the confidence of their cited sections.

1. **One acknowledge, two sources** (§2). With level 2 still asserted, a
   raster match yields level 6. Acknowledge once, then check both inputs.
2. **Two selections** (§§3, 6). Exchanging banks twice before vertical blank
   restores the original source. Neither exchange immediately updates the image.
3. **Hidden objects** (§6). A high-address opaque record with priority zero
   can suppress a lower-address record even over black in the MAME model.
4. **Shared contact** (§4). P2 action 6 on a fighter must never award coin 3.
5. **Two kinds of bank** (§§3, 7). D003 changes the Z80 program window.
   A PCM bank command affects the next voice. Test voice 15 wrapping to 0.
6. **Independent snapshots** (§§5–6). GFX writes after a palette request
   and OBJ writes after capture cannot recolour or replace an earlier line.

## 9. Media and target sets

**Documented** [ADR-0075 §3](../../adr/0075-arcade-family.md), [I 11–61,
106–123, 236–352], [D 641–646, 6488–6515, 7115–7140, 8632–8666, 8704–8738,
9248–9282], [Q 60–65, 120–125]. The middle column uses TopEmu at
`88e33b612`. Device region numbering is a proposal.

| Role | Arcade representation | Assembly |
|---|---|---|
| Program | `RegionId::MainCpu` | 4 MiB aperture. Word-swap each populated 512 KiB member. |
| Graphics | `RegionId::Graphics` | Group width 2, skip 6 at offsets 0, 2, 4, 6 within each block. `progear` uses width 1, skip 7 across eight lanes. Then apply §5. |
| Audio program | `RegionId::AudioCpu` | 0x50000 bytes. Load 0x8000 at zero, continue 0x18000 at 10000. A second member where present starts at 28000. |
| Audio samples | `RegionId::Samples` | `ssf2` has eight raw 512 KiB members. `ssf2t` has two word-swapped 2 MiB members. Follow each recipe. |
| Key | `RegionId::Key` | Validate the 20-byte member separately from its 0x20-byte staging allocation. |
| Device `qsound` | `device_sets` and a dedicated `RegionId::Other` slot | One auxiliary set, separate from game samples. Validate the entire 0x6000-byte member, SHA-1 `555f50fe5cdf127619da7d854c03f4a244a0c501`. Present the first 0x2000 bytes as 4,096 little-endian words. |
| Factory EEPROM if declared | `RegionId::NvramDefault` | Seed once, keep mutable 128-byte saves per set. |

**Documented examples** [D 7115–7139, 8632–8665, 8704–8737, 12571–12581].
`sfa` fills the lower 8 MiB of graphics with zero. `ssf2` uses 8 MiB followed
by 4 MiB of narrower capacity. At program offset zero the first member's
SHA-1 is `a8e84154a639c036413f1423aaf2312a5affa55a` for `ssf2` and
`c24769ca9568d4f6847979929b2a059e57dae6b3` for clone `ssf2u`. These are
member checks, never whole-set identities.

**Loader contract** [ADR-0075 §3](../../adr/0075-arcade-family.md).
Resolve parent, BIOS if declared and device dependencies before child loads.
Replace a matching region/base/lane chain with all its continuations.
Search ZIP, 7z or loose directories by exact length, SHA-1 and CRC32. A merged
parent defaults to the parent with `arcade_set` selecting a clone, including
nested clone members. A split set can share its parent's members. A non-merged
set can provide them all. Locate `qsound.zip` alongside the game or in the
firmware directory when needed. Missing required members produce a typed
error. Optional and undumped entries leave erased bytes. Known bad dumps
still require the declared hashes. Hash assembled regions independently of
packaging. No game, key, device bytes or derived media belong in the repository.

**Target order** [D 12571–12588, 12606–12614, 12668, 12694–12716, 12741,
12760, 12790–12813, 12838–12856]. Start with `ssf2`, `ssf2u`, `ssf2t` and
`sfa`. Follow with `sfa2`, `sfa3`, `vsav`, `xmvsf` and `mvsc`. Cover wider
panels with `avsp` and `ddsom`, rotation with `19xx` and SIMMs with `progear`.
The [plan](plan.md) distinguishes layout tests from play verification.

### Inventory support

The [socket catalogue](../../../crates/top-arcade/src/romset/cps2/inventory.rs)
and [cabinet assignments](../../../crates/top-machine-arcade/src/drivers/cps2/cabinets.rs)
cover every revision in [D] that has the standard board: 312 sets. All the originals run through the cipher of
the board. A revision lists only the sockets that differ from its parent.

The other sets are not registered:

| Sets | What they need |
|---|---|
| `ssf2tb*` | The link adapter between cabinets |
| `mvscjsing` | The single board, which does not decipher with this scheme |
| `gigaman2` | The sound board with an MCU and an OKI, and no key |

Two kinds of cabinet are registered without their rotary control, because the
host has no analog cabinet input yet (U-5670). The spinner of `ecofghtr*` and
`uecology` is absent, which the program detects, so the two rotation buttons do
its work. The paddles of `pzloop2*` read as two counts at rest. Choose a joystick
in the test menu of the game to play with the stick.

Automatic discovery requires the set's own program sockets to match, even in a
named directory or archive. An explicit audit can also diagnose missing members
of an incomplete named set. Arcade resolves the separate `qsound` device. The
independent
`cps2_test` diagnostic uses its own DSP and EEPROM timings.

**Digital Phoenix cabinets** (single-source [D 1378–1403, 1867–1872,
11050–11059, 11877–11904, 11958–11992, 12865–12905]). Their recipes replace
the main program members that hold instructions. Most keep the members of the
parent that hold only data. `ssf2ud` also replaces the Z80 socket. All require the exact 20-byte `phoenix.key` for the media audit
and the complete original DL-1425 device. The board sees only the already
plain program. Instruction and data cycles read the same words. FFFFF0..FFFFFB
selects the six OBJ output words at 400000..40000B on this profile alone.
CPU-space acknowledges retain their normal meaning.

Startup uses the generic ×16 EEPROM delays from the comparison model
([D 1835], same revision, `src/devices/machine/eeprom.cpp:42–45`, single-source).
Production timings remain unverified. `gigaman2` is described in [D 4900–4916]
(single-source).

## 10. Known unknowns

| Ledger | Evidence still needed |
|---|---|
| [U-5640](../../unknowns/U-5640-cps2-waits.md) | Sync, DTACK, refresh and audio bus grant timing |
| [U-5641](../../unknowns/U-5641-cps2-decode.md) | Power-on values, aliases, startup strobe and empty banks |
| [U-5642](../../unknowns/U-5642-cps2-eeprom.md) | EEPROM site selection, sequential read and busy times |
| [U-5643](../../unknowns/U-5643-cps2-cipher-watchdog.md) | Deadline and effect of the cipher watchdog |
| [U-5650](../../unknowns/U-5650-cps2-raster.md) | Raster phase, palette transfer and priority sampling |
| [U-5651](../../unknowns/U-5651-cps2-objects.md) | OBJ control words, wrap, arbitration and line limits |
| [U-5652](../../unknowns/U-5652-cps2-colour.md) | Colour transfer, black level and legacy masks |
| [U-5660](../../unknowns/U-5660-cps2-qsound.md) | Ready, reset, parallel bus and sample wiring |
| [U-5661](../../unknowns/U-5661-cps2-output.md) | Serial framing, attenuation and cabinet routing |
| [U-5670](../../unknowns/U-5670-cps2-panels.md) | Dial timing, lockout polarity and panel options |
| [U-5671](../../unknowns/U-5671-cps2-link.md) | Adapter memory decode and link timing |

## References

MAME contributors, tag `mame0280`, commit `ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`.
Line ranges in the text refer to the following files.

- [D] Paul Leaman and contributors, [capcom/cps2.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps2.cpp).
- [C] Paul Leaman and contributors, [capcom/cps1.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1.cpp).
- [H] [capcom/cps1.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1.h).
- [V] [capcom/cps1_v.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps1_v.cpp).
- [R] [emu/drawgfx.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/emu/drawgfx.cpp).
- [P] [emu/drawgfxt.ipp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/emu/drawgfxt.ipp).
- [L] Vas Crabb, [capcom/cps2comm.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps2comm.cpp).
- [Q] Vas Crabb, [sound/qsound.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/qsound.cpp).
- [F] [sound/qsound.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/qsound.h).
- [A] superctr and Valley Bell, [sound/qsoundhle.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/qsoundhle.cpp).
- [T] [cpu/dsp16/dsp16.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/cpu/dsp16/dsp16.cpp).

José Tejada Gómez and JTCORES contributors, commit `559abcd0394fe5dc089321dde3a4717b1f26e77c`.

- [J] [jtcps2_main.v](https://github.com/jotego/jtcores/blob/559abcd0394fe5dc089321dde3a4717b1f26e77c/cores/cps2/hdl/jtcps2_main.v).
- [W] [jtcps2_dtack.v](https://github.com/jotego/jtcores/blob/559abcd0394fe5dc089321dde3a4717b1f26e77c/cores/cps2/hdl/jtcps2_dtack.v), based on [B].
- [M] [jtcps2_colmix.v](https://github.com/jotego/jtcores/blob/559abcd0394fe5dc089321dde3a4717b1f26e77c/cores/cps2/hdl/jtcps2_colmix.v).
- [S] [jtcps2_obj_scan.v](https://github.com/jotego/jtcores/blob/559abcd0394fe5dc089321dde3a4717b1f26e77c/cores/cps2/hdl/jtcps2_obj_scan.v).

Other evidence and integration references.

- [B] Loïc Petit, [DL-1827](https://petitl.fr/cps2/DL-1827.pdf#page=5),
  2025-05-15 PDF, sheet 5, bus control states.
- [E] TopEmu, [Microwire protocol](../../../crates/top-cart/src/microwire.rs#L27-L76)
  at `88e33b612`, citing Microchip DS20001749K. Generic protocol only.
- [I] TopEmu, [Arcade region assembly](../../../crates/top-arcade/src/romset.rs#L285-L350)
  at `88e33b612`, `romset.rs:11–61,106–123,236–352`.
