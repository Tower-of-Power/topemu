<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System III (CPS-3) hardware research

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps3`
- Board: `crates/top-arcade-cps3`
- Unknown range: U-5680..U-5719
- Scope: the six original games, CD installations and factory NoCD sets.
- Recommendation: exercise `sfiii3n` first. It uses all six populated positions
  and needs no drive. Pair it with `sfiii3` for the install test and use
  `sfiii2` for the display change. See the [implementation plan](plan.md).

## Library and hardware boundary

**Product decision** [ADR-0075](../../adr/0075-arcade-family.md). One Arcade
driver runs both configurations. The title alone cannot select the cartridge,
disc revision, SIMM population or cabinet controls. Resolve those from the
selected set. The installed bytes belong to that cabinet's saves. Keep the
original archive and disc read-only. Exclude replacement-CPU conversions
and multi-game boards from these profiles.

## Confidence and scope of evidence

Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md), **Documented** means
`single-source` unless marked `official`. **Verified on hardware** is a
cited `hw-measured` observation, limited to the reported signal and board.
**Cross-checked** identifies the specific agreement between sources. An OS
driver corroborates register numbers but cannot establish arcade timing or
`consensus` between emulators. **Inferred** marks arithmetic or a deduction.
**Unknown** refers to §10. Labels apply to the following paragraph or table.
Bracketed letters identify [references](#references) with line numbers.
Addresses, register offsets and masks are hexadecimal bytes. Bit numbers,
counts and clock rates are decimal unless stated otherwise.

This is a source audit. No cabinet, emulator, game or external media was run.
[D] includes a PCB survey, reports of measurements and a software model.
They have different weight. Agreement between parts of that driver counts once.

## 1. Board and cartridge

**Documented** [D 141–168, 190–207, 282–348, 391–398, 416–427, 446–455].
The cartridge at CN5 contains the main processor (Capcom DL-3229 SCU),
512 KiB of boot flash (29F400) and, on some revisions, a 512-byte FM1208S
ferroelectric RAM. The battery supplies the processor. Its volatile security
state, the boot program in flash, the cartridge FRAM and the motherboard's
128-byte 93C46 settings store have separate lifetimes. Losing the battery
can make the original cartridge unusable while leaving the flash intact.

The motherboard connects work DRAM to the DL-2829 CCU. DL-2729 is the PPU,
DL-2929 the I/O controller, DL-3329 the sound unit with separate SS SRAM,
DL-3429 the DMA/bus controller and DL-3529 the SIMM selector. SS foreground
generation in the sound unit is a hypothesis. The board has seven SIMM
connectors. Position 7 is empty for all six games [D 209–223].

**Documented** [D 161–188, 190–196, 858–860, 2172–2177, 2384–2388].
The reference represents cartridge key material by two 32-bit quantities.
That gives a 64-bit interface, without establishing the total retained state.
The CPU executes protected boot and game instructions. Installation transfers
disc data to flash with lane rearrangement. Program protection does not imply
a cipher on every SCSI sector, graphics fetch or PCM byte. Keep the cartridge
as a required device with distinct instruction, operand and DMA transactions.
The address function and the coverage of each window are specified in
`crates/top-arcade-cps3/src/cartridge.rs`. The key pair of each title is in
its recipe, `crates/top-arcade/src/romset/cps3.rs`. NoCD describes the media requirement
and says nothing about security. **Unknown** (U-5680, U-5682) covers the exact
silicon, retained configuration and revision-specific behaviour.

## 2. Clocks, raster and interrupts

**Documented** [D 258–265, 285–286, 345–346, 420–421, 507–552, 2473–2512],
[A 39–46]. The right column is **inferred** from nominal frequencies.

| Domain | Source | Consequence |
|---|---|---|
| SH-2 | 6.25 MHz cartridge oscillator, ×4 in [D] | 25 MHz, 40 ns per core cycle |
| Raster | 42,954,545 Hz divided by 6, 455 counts | 2,730 crystal periods per line, 15,734.266 Hz |
| Vertical | 262 programmed plus 2 | 264 lines, 720,720 periods, **59.5994908 Hz** |
| Standard pixels | crystal / 5 | 8,590,909 Hz, 546 dot periods per line |
| Wide pixels | crystal / 4 | 10,738,636.25 Hz, 682.5 dot periods per line |
| SSU and DAC | crystal / 2 and / 3 respectively | separate input clocks, about 21.477 and 14.318 MHz |
| PCM | DAC input / 384 in [A] | crystal / 1,152, **37,286.9314 stereo frames/s** nominal |
| SCSI controller | 10 MHz in [D] | 100 ns per model clock |

**Verified on hardware** [D 285–286, 2490–2497], as reported in the board
survey. DAC pin 12 measured 14.3181667 MHz. Video measurements were 8.602
and 10.73 MHz, H 15.73315 kHz and V 59.59 Hz. These support the scale.
They do not measure the PCM frame strobe or prove exact divisors. The PCB
also shows 60 MHz and 3.6864 MHz oscillators. Their distribution and the
SCSI clock need confirmation (U-5681, U-5684, U-5700).

**Documented** [D 507–552, 1086–1098, 4384–4388], [B 7–18].
*2nd Impact* selects 4:3 or 16:9 in the operator game settings. At PPU
base 040C0000, words +60/62/64/66 give H sync end, blank end, screen end
and total end. +70/72/74/76 are their vertical counterparts. Reported
decimal values are 42/111/495/454 (standard) and 35/118/613/454 (wide),
with 3/21/245/262 vertically in both modes. [D 548–551, 2487] specifies
different total encodings. Horizontal counts are 454 + 1 = 455 per
line and vertical lines are 262 + 2 = 264 per frame. The sync and
total counters use a different scale from the active width. +80 bits
2..0 select modes 3 and 5 in the notes. Bits 3 and 4 may select flips.

**Inferred** [D 507–519, 1086–1098, 2490–2497]. The active intervals
are 495 − 111 = 384 and 613 − 118 = 495, both 245 − 21 = 224 lines high.
That gives **384 × 224** and **495 × 224** by subtraction. The
measurement note calls the second mode **496 × 224**.
Preserve the programmed interval, the nominal wide output and the aspect
ratio as distinct quantities. There is no evidence here for stretching the
standard picture or rounding every wide line to 683 clocks (U-5690).

**Documented** [D 22–23, 481–483, 1384–1406, 1832–1834, 2060–2062,
2159–2163, 2248–2264, 2485–2489]. Rising VBlank requests SH-2 level 12.
Character and palette completion share level 10 in the model. List copy
drops its own busy bit. Acknowledge by writing the matching board port
(§3). CPU vector acceptance alone leaves the board latch set. Under the
automatic vector rule [H 72–74] these are vectors 70 and 69 respectively.
No programmable scanline interrupt is established. The other clear ports
alone cannot identify a raster or SCSI source (U-5691).

## 3. Bus map and SH-2 delta audit

**Documented** [D 1319–1382, 1411–1447, 1505–1529, 1684–1787,
2109–2177], [H 23–35, 83–96], [K 10–22]. Inclusive ranges. Use big-endian
byte lanes on the SH-2. A longword's first byte is D31..24. This table
covers the populated windows in `0x0000_0000..0x07FF_FFFF`. For the SH7604
comparison model add `0x2000_0000` for cache-through accesses up to
`0x27FF_FFFF`. Preserve the access class before board decode. No evidence
here for mirroring these windows throughout 08000000..1FFFFFFF or for a
specific value in holes (U-5681).

| Physical range | Access | Device |
|---|---|---|
| 00000000..0007FFFF | R | Cartridge boot flash, including reset vectors |
| 02000000..0207FFFF | R/W | 512 KiB work DRAM |
| 03000000..030003FF | R/W | FRAM test window, odd bytes used on early boards |
| 04000000..0407FFFF | R/W | 512 KiB sprite, tilemap and line-table DRAM |
| 04080000..040BFFFF | R/W | Colour SRAM, 16-bit entries |
| 040C0000..040C00AF | subset | PPU control, read status at +0C, §§6–8 |
| 040E0000..040E02FF | subset | PCM voices and gates, §9 |
| 04100000..041FFFFF | R/W | One of eight 1 MiB character RAM banks |
| 04200000..043FFFFF | R/W | 2 MiB data flash aperture |
| 05000000..05000007 | R | Two cabinet longwords |
| 05000008..05000009 | W | Coin outputs |
| 05000A00..05000A1F | R | Possible development switches, FFFF in [D] |
| 05001000..05001203 | subset | EEPROM controller, §5 |
| 05040000..0504FFFF | R/W | SS SRAM, byte lanes +1 and +3 |
| 05050000..0505002B | W | SS control, same lanes |
| 05100000, 05110000, 05120000, 05130000 | W | Four bytes each, clear levels 12, 10, 14 and 6 respectively |
| 05140000..05140003 | R/W | 33C93A indirect ports at +1 and +3 |
| 06000000..067FFFFF | R/W | Program flash, SIMM 1 |
| 06800000..06FFFFFF | R/W | Program flash, SIMM 2 if present |
| 07FF0048..07FF004B | W | Bit 0 changes during installation, function unknown |

**Unknown** (U-5680). [D 166–168, 186–188, 420–421, 449–450, 465, 2476]
mentions both HD6417099 and an SH7014 lineage. HD6417095 appears in a
replacement context. The driver models SH7604. None of those facts identifies
the original SCU as a stock HD6417095. [H 153] also tracks the generic stepping
question. The following is the **Documented** SH7604 baseline (`official`
Hitachi sections as cited by [H, K, M]), with TopEmu source observations in
the last column. Treat every CPS-3 equivalence as provisional.

| Unit | SH7604 contract | Reuse and remaining board work |
|---|---|---|
| Reset, INTC | PC then SP from 0/4 on power-on. IPRB FFFFFE60, VCRA–D 62..68 on that page, ICR/IPRA/VCRWDT FFFFFEE0/E2/E4. Highest level above SR.I wins. | [H 40–78], [T 112–134, 4023–4028]. Feed encoded IRL and reset. Verify straps, vector mode and concurrent requests. NMI input is a level and can lose short pulses. |
| FRT | FFFFFE10..19, 16-bit counter at CPU / 8, 32, 128 or external edges. Two compares, overflow, capture. | [M 23–30], [T 1665–1673]. Reuse timer and flags. Confirm external wiring and register latency. |
| DMAC | Two channels at FFFFFF80/90, vectors FFFFFFA0/A8, DMAOR FFFFFFB0, request select FFFFFE71/72. Byte, word, long or four longs. | [M 4–21, 420–436]. Independent requester, no cache snoop. DACK output absent. Check DREQ routing separately from PPU transfers. |
| WDT | FFFFFE80..83, keyed word writes, interval IRQ or watchdog reset. | [M 23–30], [T 65–80]. Keep the optional HA16103 board watchdog separate [D 290–291]. |
| Cache | CCR FFFFFE92, 4 KiB, 64 sets of four 16-byte lines, write-through. Purge at 40000000, tags at 60000000, direct data at C0000000. | [K 10–32], [T 1651–1744]. [D 2169–2176] identifies execution in the first 1 KiB of the data array. Internal hits never reach the board bus. Verify the SCU's array modes before assuming a separate SRAM. |
| BSC | BCR1/BCR2/WCR/MCR FFFFFFE0/E4/E8/EC, refresh FFFFFFF0/F4/F8. Area 0 width from pins. | [H 83–96], [P 647–678, 1044–1052]. Seven stored words and keyed writes. The register file alone supplies no physical split, refresh schedule or WAIT waveform. |
| Other units | SCI FFFFFE00..05, standby FFFFFE91, DIVU FFFFFF00..3F, UBC FFFFFF40..78. | [H 23–35], [M 23–30], [P 23–42]. Retain core behaviour. No evidence for a second CPU or Sega serial peer. |

**Inferred** [D 297–305, 313–316, 1411–1443, 1505–1535], [H 83–96].
Four byte lanes form a program longword. Graphics use two byte lanes twice.
An x16 DRAM marking or a 32-bit software access cannot establish external
port width or latency. Start bus tests at the SH7604 minimum of two clocks
per physical cycle, then vary widths, idle and wait insertion. Do not assign
32X ROM or SDRAM timings to these windows (U-5681). [T 1665–1673, 1808–1823],
[M 420–436] also expose a time-domain dependency addressed in the plan.

## 4. SIMMs, sets and installation

### Population and identity

**Documented** [D 209–223, 313–337, 2432–2471, 2516–2574, 4355–4445].
The capacity columns below give MiB in physical positions 1 through 6.
Each NoCD member after the 512 KiB cartridge is a 2 MiB byte-wide flash
image. Counts exclude the cartridge. These are representative pairs by
title. Regions and revisions can differ across a row.

| Title | CD | NoCD | MiB by position | NoCD chips | Inventory lines in [D] |
|---|---|---|---|---|---|
| Red Earth | `redearth` | `redearthn` | 8, –, 16, 16, 4, – | 22 | 2579–2585, 2861–2912 |
| New Generation | `sfiii` | `sfiiin` | 8, –, 16, 16, 4, – | 22 | 2612–2618, 2968–3020 |
| 2nd Impact | `sfiii2` | `sfiii2n` | 8, 8, 16, 16, 16, – | 32 | 2653–2659, 3075–3147 |
| JoJo's Venture | `jojo` | `jojon` | 8, 8, 16, 16, 4, – | 26 | 2677–2683, 3149–3209 |
| 3rd Strike | `sfiii3` | `sfiii3n` | 8, 8, 16, 16, 16, 16 | 40 | 2774–2780, 3335–3424 |
| JoJo's Bizarre Adventure | `jojobar1` | `jojoba` | 8, 8, 16, 16, 16, – | 32 | 2823–2829, 3699–3771 |

**Documented** [D, inventory lines above]. SHA-1 anchors for admission.
The first two columns of digests belong together. The last identifies the
other cartridge. Check every populated NoCD member separately against the
pinned inventory before use.

| CD set | Cartridge SHA-1 | CHD header SHA-1 | NoCD cartridge SHA-1 |
|---|---|---|---|
| `redearth` | `acc37e830dfeb9674f5a0fb24f4cc23217ae4ff5` | `034c375c3f2f68723eef530b40da909a7be7b556` | `660ca716960ec761038e5ad4de636be13b0dddd8` |
| `sfiii` | `d8b525cd27e584560b129598df31fd2c5b2a682a` | `20aa46f8ffeb235205dc95cfd8fba42c7d102355` | `86319987f9af4afd272a2488e73de8382743cb37` |
| `sfiii2` | `5a12d6ea6734df5de00ecee6f9ef470749d2f242` | `a0c11a5c3057dc1ad3962aa38adf95acb3430bec` | `4323deda2789f104b53f32a663196ec16de73215` |
| `jojo` | `03b91f0fbd5be56d24feed4698c7543d4df07837` | `dc6e74b5e02e13f62cb8c4e234dd6061501e49c1` | `c746c7bb5359acc9adced817cb4870b1912eaefd` |
| `sfiii3` | `f094c2eeaf4f6709060197aca371a4532346bf78` | `5a090956fc6d68e496ac42854199059898f2fe16` | `60b4b9adeb030a33059d74fdf03873029e465b52` |
| `jojobar1` | `f0c7e6abb205a16dab7a114e017b193521071a4b` | `8628d3fa555fbd5f4121082e925c1834b76c5e65` | `9e129b454a376606b3f7e8aec64de425cf9c635c` |

**Quirk 1.** [D 2823–2853, 3699–3771, 4432–4445]. `jojoba` is the
991015 NoCD parent. Its 990927 CD clone `jojobar1` must not inherit the
parent's chip requirements. Conversely `sfiii3n` must not inherit the disc
of `sfiii3`. Preserve the parent as a search location in both directions.

### Lanes and commands

**Documented** [D 1411–1500, 1505–1536, 1560–1590, 1628–1681,
2320–2326, 2336–2341, 2350–2380]. In positions 1 and 2, chip n supplies
byte n of each longword, n = 0..3, at chip address equal to the longword
index. Only strobed lanes see commands. On the data side write a word to
PPU +88. Values 02..09, 0A..11, 12..19 and 1A..21 select positions 3..6.
Within each group, successive bank pairs select chip pairs 0/1, 2/3, 4/5
and 6/7. Even banks expose the first MiB of each chip, odd the second.
A partial position 5 has only chips 0 and 1. Missing pairs read all ones
in the model. The PCB survey also allows a larger replacement there.

**Quirk 2. Inferred** from [D 601, 1411–1443, 1491–1499, 1820–1830,
1901–1910, 2365–2373], [E 114, 136–145], [A 96–123]. Label consecutive
bytes on the two chips A0,A1 and B0,B1. The SH aperture and character
stream see A0,B0,A1,B1. PCM sees B0,A0,B1,A1. For a pair-aligned palette
copy the resulting words are A0:B0 then A1:B1 (high:low). Do not apply a
single host-endian cast to all three consumers. Test the odd palette
case independently (§8).

**Documented** [F 59, 194–195, 505–507, 547–568, 595–604, 640–736,
778–848, 926–958]. MBM29F016A model, byte addresses **on one chip**.
An entry sequence writes AA at 555 then 55 at 2AA. The command goes to
555. [F] accepts longer address aliases too. An erased byte reads FF.

| Request | Action after entry | Observable result |
|---|---|---|
| Identify | 90 | Offsets 0 and 1 give manufacturer 04 and part AD |
| Array read | F0 also accepted directly | Resume stored bytes |
| Program | A0 then a byte at its destination | Poll completion before reusing that chip |
| Erase sector | 80, repeat entry, 30 within sector | 64 KiB selected from 32 sectors |
| Erase chip | 80, repeat entry, 10 at 555 | All 2 MiB erased |

**Cross-checked** [J 39–43, 299–309, 477–488, 2000], [C 1662–1666,
2438–2443, 2538–2545] support the AMD-family command sequence and geometry
for related parts. Linux lists **AMD** Am29F032B as a 4 MiB x8 part with
64 sectors and device ID 41. No cited CPS-3 configuration establishes a
Fujitsu 29F032 or its wiring. Never infer one from a 32 **Mbit module**.
[F] toggles D6 and D2 on erase polls and permits direct byte replacement
on this model. The latter is weak evidence for programming a zero back
to one. **Unknown** (U-5683) covers actual polling, bit transitions, aliases,
program enable and interrupted operations.

### CD path

**Documented** [D 190–207, 296, 311–312, 2163, 2481–2483].
The board notes name an AMD 33C93A-16 and a Panasonic CR504-KCM 4× drive.
The model uses a WD33C93A initiator at ID 7 and CD target at ID 1.
Read 05140001 for auxiliary status, write it to select a register.
05140003 accesses that register. On an empty installation P1 action 1
accepts programming and action 2 cancels. The survey reports 25–30 minutes,
varying with population. A later CD boot can still ask for the disc.
Let the guest decide when to reinstall and how to recover.

**Cross-checked** [W 36–67, 166–203, 207–247], [L 35–90, 100–133].
Common controller register numbers and command meanings follow. The
auxiliary and completion bytes have different lifetimes.

| Index | Role |
|---|---|
| 00..02 | Own ID, control, selection timeout |
| 03..0E | Up to twelve command descriptor bytes |
| 0F..11 | Target LUN, command phase, synchronous transfer parameters |
| 12..14 | Remaining byte count, most significant first |
| 15..16 | Destination then source ID |
| 17 | Controller status. Examples include 11 selected, 16 select/transfer complete, 42 timeout |
| 18 | Command. 00 reset, 01 abort, 06/07 select with/without ATN, 08/09 select and transfer with/without ATN, 20 transfer information |
| 19 | Data port, service while auxiliary bit 0 requests data |
| 1F | Auxiliary. D7 interrupt pending, D6 ignored command, D5 busy, D1 parity error, D0 buffer ready |

**Documented** [W 497–663, 1069–1075, 1118–1144, 1634–1660].
Normal register streams advance the selector. Command, data and auxiliary
accesses hold it. Reading 17 services a pending interrupt. PIO bytes
advance the transfer and the target can change phase before the count
runs out. Keep target status and sense separate from controller errors.
The model masks pending interrupt on the auxiliary port during buffer
service. Verify that detail, interrupt wiring, DMA use, drive identity,
commands, track formats and timings against a stock installation (U-5684).

## 5. Cabinet, settings and expansion

**Documented** [D 306–312, 318–322, 354–385, 1689–1759, 2179–2246].
Inputs are active low. JAMMA supplies directions and the first three
buttons. CN1 carries the remaining actions, including P2 action 6 which
appears in the first input longword.

| Port | Bit positions in ascending order |
|---|---|
| 05000000 | 0..6 P1 up, down, left, right, actions 1..3. Repeat at 8..14 for P2 |
| Same | 16 service credit, 17 momentary test, 24/25 coins, 26 P2 action 6, 28/29 starts |
| 05000004 | 17..19 P1 actions 6,5,4 then 20..21 P2 actions 4,5 |
| 05000008 word | Outputs 0/1 low lock the slots, 4/5 drive counter signals |

*Red Earth* uses Start for orb changes too. In both JoJo games action 4
is Stand. Keep unassigned switches released. Some early boards have an
RS-232 transceiver, CN3, extra SRAM and battery. Functions of those
options, volume switches, lamps, second counter wiring and the apparent
development reads are **unknown** (U-5710).

**Quirk 3. Documented** [D 292–294, 1697–1746, 2267–2271, 2502].
Relative to 05001000, word writes at +80..FF update the 128-byte image.
A read at +100..17F selects the corresponding word and returns zero.
+200 gives status (zero in the comparison) and +202 returns latched
data. A zero write to +180..1FF precedes programming in the notes.
Its erase effect, busy period, power-on image and byte strobes are
**unknown** (U-5685). Do not substitute direct serial pins at these ports.

## 6. PPU, display list and tilemaps

**Documented** [D 480–546, 1339–1406, 1684–1687, 2131–2141].
Word offsets below are byte displacements from 040C0000. +0C reads busy
bits 0 list, 1 character and 2 palette. Writes to that address instead
affect scroll pair 3. +00..1F hold eight pairs of 10-bit X,Y offsets.
+20..5F contain four maps. +60..80 select timing and scaling (§2).
+82 starts list capture, +86 bits 2..0 page character RAM and +88 pages
data flash. +96/+98 and +A0..AE control the two other transfers.
The notes record initial writes at +84 and +8E without proving a function.

### List and objects

**Quirk 4. Documented** [D 1119–1269, 1384–1406]. The comparison captures
the list and global offsets when +82 changes from 9 to 8 considering
only bits 3 and 0, while idle. The reported write train contains both
edges. Test edits on either side of the strobe. The delay of 4 µs in
[D] is a scheduling approximation (U-5691).

A group occupies 16 bytes. Start at sprite RAM offset zero and stop
before a group with bit 31 set in its first longword or at byte 2000.
The model visits groups then children in increasing address order.
Later opaque pixels cover earlier ones. Fields below are longword bits.

| Record | +00 | +04 | +08 |
|---|---|---|---|
| Group | 30..28 scroll pair, 24..16 child count, 14..0 child base in 16-byte units | X 25..16, Y 9..0 | 30/29 select group depth/palette, 28/27 flips, 26 effect, 25 depth, 24..16 palette |
| Child | Tile attributes below | X 25..16, Y 9..0 | 30..24 height minus one, 22..16 width minus one in pixels, 5..4 map, 3..2 Y size, 1..0 X size |

The capture in [D] uses all 15 base bits, but display uses 256-byte
alignment. Use aligned examples first. Child +00 and map cells use bits
31..17 for character number, 12/11 for X/Y flip, 10 for palette effect,
9 for a 64-pen group when set (256 otherwise) and 8..0 for the palette.
Combine flips by parity. Either effect flag enables the effect. Palette
and depth overrides are independent. Verify exceptional bits and selector
priority in JoJo (U-5692).

Size codes 1, 2 and 3 mean one, two and four source cells on that axis.
Y code zero is skipped. X code zero with nonzero Y inserts scanlines of
the selected map at this point in the list. Otherwise advance codes down
columns first. The destination dimensions stretch the whole object.
For unflipped objects use the group, local centre and scroll pair, subtract
half the width and add half the height before converting the upward Y axis
to screen coordinates. [D] biases X by one and reflects Y about 1023 then
subtracts 17. Wrap on ten bits and interpret the upper half as negative.
Flips reverse both cell placement and texels. Exact centres, odd sizes,
clipping and gaps under zoom need hardware tests (U-5692).

### Map strips and SS

**Documented** [D 492–506, 1002–1051, 1174–1196]. For map n add 10 × n
(hex stride) to +20. Words +0/+2 give X/Y scroll. +4 low five bits are
a proposed width. +6 bits 15/14 enable display and line scroll, 13 is a
candidate line zoom, 11/10 flip X/Y. At +8 bits 14..8 and 6..0 select
line and map bases in 4 KiB units of live sprite RAM. Each map is modelled
as 64 × 64 row-major cells of 16 × 16 pixels.

For a strip, the first screen row is the 10-bit complement of child Y
plus global Y taken together, minus 18, wrapped. Advance down by the
requested pixel height. In [D] the vertical map position is that row plus
scroll Y plus four modulo 1024, reflected for Y flip. Select the following
tile row with the same fine Y. Line scroll adds the upper word's low ten
bits at line index (position + 16) modulo 1024. X flip reverses columns
and inverts local X flip. The offsets and the second line word need
confirmation (U-5692).

**Quirk 5. Documented** [D 555–581, 923–932, 970–984, 1054–1084,
1274–1307, 1313–1330, 1762–1787, 2156–2157]. Four main maps share
the object list. SS is a separate final overlay after global scaling.
Count SS offsets in connected bytes. Logical offset n is at CPU byte
2n+1 relative to its window in the big-endian lane model. The prose
in [D] calls the lanes even, in conflict with its mask (U-5693).

- SS bytes 0000..1FFF hold 64 × 64 two-byte cells, low byte first.
  Bits 8..0 choose a glyph, 13..9 a group, 14/15 flip Y/X.
  At 2000 the reference reads a horizontal displacement every two
  bytes, indexed by the preceding scrolled line modulo 512. Wrap X at 512.
- At 4000..7FFF are 512 glyphs of 32 bytes, 8 × 8 pixels at four bits,
  low nibble first. Pen zero passes the main image through.
- In the control window, 00..06 and 09..0F cover horizontal and
  vertical timing. 07/08 and 10/11 hold scroll low then high, 12 adds
  groups in units of 32, 13/14 are candidate clock and flip controls.
  [D] uses only a page bit of vertical displacement. Test the JoJo meter
  and whole-screen flips before generalising.

## 7. Character RAM and decompression

**Documented** [D 909–919, 970–984, 1339–1382, 1845–2107].
Eight MiB hold 32,768 characters of 256 bytes. One row uses 16 byte
pens even in six-bit mode. CPU paging selects a 1 MiB window. A DMA
destination addresses the entire store. Track modified characters from
both writers, including changes while a list is pending.

At +96 write the low 16 bits of the list's **longword index** in
character RAM. +98 bits 5..0 supply the high part and bit 6 requests
execution. Read triples of longwords. Bit 24 in the first ends the
list before executing that record. Bits 23..21 select the operation.
For pixel transfers the low 21 bits plus one count groups of eight
output bytes. The second longword is a destination in eight-byte units.
The third is a source in two-byte units on the data bus, where byte
400000 is the start of position 3. Example: source 200000, destination
20, length field 1 targets the first 16 bytes of character 1.

| Operation | Input and output |
|---|---|
| 0 | Copy raw bytes, seen on *Red Earth* |
| 4 | Select the two-byte expansion table at the source. [D] notes a word count minus one and models a reference to the source |
| 2 | Six-bit stream. An input with D7 set selects one of 128 pairs by the low seven bits. Otherwise it supplies one token. A token with D6 clear sets and emits the literal. D6 set repeats the previous six-bit pen another 1..64 times from the low six bits plus one. Initial pen zero |
| 3 | Eight-bit stream. A control byte describes eight inputs, high bit first. Set selects a pair as above, clear a literal byte. Two equal consecutive literals make the next expanded byte a count. Emit that many plus one additional copies modulo 256, then leave count mode |

**Quirk 6.** Expansion precedes run interpretation. For example, a pair
of 05 and 42 in mode 2 gives four pens of value 5. In mode 3 a literal
pair 05,05 followed by 01 also gives four. The reference links mode 3
to Sean's stage in `sfiii`. Preserve partial pairs, control bits and
repeat state across a pause. **Unknown** (U-5694) covers overruns,
table capture, unsupported commands and malformed lists. Bound every
read and write independently of guest lengths. The model's 100 µs
completion delay is explicitly unmeasured (U-5691).

## 8. Palette, effects and final picture

**Documented** [D 25–45, 644–645, 741–790, 934–966, 1086–1117,
1274–1307, 1793–1836, 2109–2119, 2130, 2503].

1. **Quirk 7.** The 256 KiB aperture holds **131,072 words**. The
   65,536-entry palette setting in [D] covers only the lower half of
   its colour store. The main compositor retains 17 index bits. Test
   indices 00000 and 10000 with different colours. R, G and B occupy
   bits 4..0, 9..5 and 14..10. Retain bit 15. [D] places each component
   on DAC bits 7..3, giving a digital maximum of 248.
2. Direct word writes change the colour without fading. DMA takes the
   same source word units as §7 at +A0/A2 and a 17-bit destination
   entry at +A4/A6. +AC supplies the low count, +AE bit 0 the high
   count and bit 1 starts. [D] exchanges neighbouring source word
   indices and neighbouring destination indices independently (§4).
   Keep partial-word, odd-start and wrap tests separate.
3. The four control bytes +A8..AB apply to red, green, unused and blue.
   Bit 6 enables adjustment per channel. With bit 5 clear multiply
   the five-bit channel by the low five bits and divide by 32 rounding
   down. With bit 5 set do that to the distances of both operands
   from 31, then subtract the result from 31. This gives darkening
   and flash toward white during transfer. For input 20 and control
   50 hex the result is 10 decimal. Preserve bit 15.
4. Pen zero is transparent. Ordinary pixels select a group of 64 or
   256 plus the pen. The effect often called alpha operates on the
   underlying **index**. In the 64-pen case the low four pen bits
   set index bits 13..16. In the 256-pen case pen bit 0 sets bit 15
   and group bit 0 sets bit 16. [D] uses OR. Replacement gives a
   different result when the underlying bits already contain ones.
   No continuous RGB opacity factor is established (U-5695).
5. Words +6E and +7E use 40 hex for unity. The reference advances
   by scale/64 source pixels per output pixel on each axis, taking
   the integer coordinate. Resolve the resulting index to RGB and
   add SS. Its upper limit of 80 hex and the remaining zoom controls
   are provisional (U-5692).

## 9. PCM audio

**Documented** [D 283–288, 306–308, 345–346, 885, 2143, 2350–2379,
2507–2512], [A 39–50, 58–134, 137–185], [S 39, 55].
Sixteen independent voices occupy 20 hex bytes each from 040E0000.
The following are longword offsets in bytes, with the upper halfword
first on the SH-2. Update sound to the strobe before merging a masked
write. Read back the programmed fields.

| Offset | D31..16 | D15..0 |
|---|---|---|
| 00 | Unknown | Unknown |
| 04 | Start low | Start high |
| 08 | Unknown | D0 loop enable |
| 0C | Unsigned pitch step | Loop low |
| 10 | Unknown | Loop high |
| 14 | End low | End high |
| 18 | Second end low | Second end high |
| 1C | Gain A | Gain B |

**Quirk 8.** The gate word at 040E0200 uses one bit per voice, bit 0
for voice zero. A 0→1 transition resets position and fraction. Rewriting
one does not retrigger. Zero silences the voice. At the exclusive +14
end a non-looping voice falls silent with its gate still set in [A].
Looping retains overshoot past the end at the loop point. +18 normally
matches +14 in the report. Unequal ends, readback after stopping,
invalid loops and the boot write at 040E0210 remain **unknown** (U-5701).

**Documented** [A 84–131], [S 39, 55]. Addresses count bytes from the
data bus origin in §7. Read signed eight-bit PCM directly from the
installed SIMMs in the order of §4. The comparison needs no SH-2 DMA
per sample or PPU bank change. At the nominal cadence in §2 sample the
integer position, then advance by step/4096. Thus 0800 hex repeats
each source byte twice and 1000 advances one per output. Retain twelve
fraction bits. No interpolation is evident.

**Inferred** [A 76–77, 90–91, 123–128], [D 2508–2512]. The comparison
uses a signed 16-bit gain per side and sums products with a normalising
divisor of 2²³. The chip comments label A right and B left but the
board routes the streams in reverse order. Preserve the two sums through
the deterministic mixer. Confirm polarity, channel order, clipping,
JAMMA mono routing, contention and sample clock separately (U-5700).

## 10. Known unknowns

| Ledger | Evidence still needed |
|---|---|
| [U-5680](../../unknowns/U-5680-cps3-scu.md) | Which SH-2 peripheral and cache configuration is present in the original DL-3229? |
| [U-5681](../../unknowns/U-5681-cps3-bus.md) | Which port widths, WAIT cycles, mirrors, clock sources and reset signals are wired on each board revision? |
| [U-5682](../../unknowns/U-5682-cps3-cartridge.md) | Which original cartridge revisions populate FRAM and which persistent devices does each diagnostic expect? |
| [U-5683](../../unknowns/U-5683-cps3-flash.md) | Which flash variants, address aliases, program rules and busy responses occur on populated SIMMs? |
| [U-5684](../../unknowns/U-5684-cps3-scsi.md) | Which controller signals, target responses, sector layouts and transfer times does the original installer require? |
| [U-5685](../../unknowns/U-5685-cps3-eeprom.md) | How are word writes, erase, ready state and byte lanes translated to 93C46 cycles? |
| [U-5690](../../unknowns/U-5690-cps3-raster.md) | How many active dots and which latch edges define wide mode and the transition between modes? |
| [U-5691](../../unknowns/U-5691-cps3-irq.md) | When do list, character and palette transfers take effect and which interrupts can coincide with VBlank? |
| [U-5692](../../unknowns/U-5692-cps3-objects.md) | What limits list traversal and how are map strips, flips, priorities and zoom rounded at pixel boundaries? |
| [U-5693](../../unknowns/U-5693-cps3-ss.md) | Which lanes and scroll, timing and flip fields drive the SS layer? |
| [U-5694](../../unknowns/U-5694-cps3-character.md) | How are table changes, run overruns, unknown commands and the last character RAM byte handled? |
| [U-5695](../../unknowns/U-5695-cps3-colour.md) | How are upper palette bits, odd transfers, fades and overlapping effect pixels resolved? |
| [U-5700](../../unknowns/U-5700-cps3-mixer.md) | Which divider, fetch order, gain law, speaker routes and saturation limits apply to the SSU? |
| [U-5701](../../unknowns/U-5701-cps3-voice.md) | What distinguishes the two end fields and what happens on live updates, invalid loops or a natural stop? |
| [U-5710](../../unknowns/U-5710-cps3-expansion.md) | Which I/O revisions connect the development inputs, serial port, lamps, volume and second coin counter? |

## References

Numbers after a letter refer to lines in the named revision. All MAME
citations use tag `mame0280`, commit
`ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`. Inventory facts and software
observations describe that revision only.

- [D] MAME contributors, PCB survey, board model and set inventory,
  [mame/capcom/cps3.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps3.cpp).
- [B] MAME contributors, presentation choices,
  [mame/layout/sfiii2.lay](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/layout/sfiii2.lay).
- [A] Philip Bennett and MAME contributors, sound model,
  [mame/capcom/cps3_a.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps3_a.cpp).
- [S] Same, sample type,
  [mame/capcom/cps3_a.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/capcom/cps3_a.h).
- [E] MAME contributors, byte addressing conventions,
  [lib/util/endianness.h](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/lib/util/endianness.h).
- [F] MAME contributors, flash model,
  [devices/machine/intelfsh.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/intelfsh.cpp).
- [W] MAME contributors, controller model,
  [devices/machine/wd33c9x.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/machine/wd33c9x.cpp).
- [L] Linux v6.12, [SCSI controller definitions](https://github.com/torvalds/linux/blob/v6.12/drivers/scsi/wd33c93.h).
- [J] Linux v6.12, [JEDEC flash identification](https://github.com/torvalds/linux/blob/v6.12/drivers/mtd/chips/jedec_probe.c).
- [C] Linux v6.12, [AMD-family command set](https://github.com/torvalds/linux/blob/v6.12/drivers/mtd/chips/cfi_cmdset_0002.c).

TopEmu audit at `88e33b6127c586705d982486c9ca258ef9913e63`.
Hitachi section references are through the cited module headers, especially
*SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0, §§4–14.

- [H] [SH7604 contract](../../../crates/top-sh7604/src/lib.rs#L23-L96).
- [T] [CPU bus, inputs and cache path](../../../crates/top-sh7604/src/master.rs#L1585-L1823).
- [K] [Cache and aliases](../../../crates/top-sh7604/src/cache.rs#L10-L32).
- [M] [DMA and peripherals](../../../crates/top-sh7604/src/dma.rs#L4-L30).
- [P] [Peripheral register file](../../../crates/top-sh7604/src/peripherals.rs#L1044-L1052).
