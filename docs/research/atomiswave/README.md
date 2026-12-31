<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sammy Atomiswave hardware research

- 2026-12-29 · System X · Arcade driver proposal `atomiswave`
- [Implementation plan and reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- First target is the Sammy AM3AGA-04, a two-player JAMMA panel and a
  Type 1 cartridge. Qualify the later Sega motherboard separately.

A Dreamcast-sized memory system makes a useful first test possible. Run the
same SH-4 program from RAM on both boards, submit a list, read back a pixel
and play a sample. The first differences to expect at **reset** are a much
smaller writable boot device, SRAM where the console has settings flash,
a ROM board behind G1, and cabinet inputs split between Maple and G2.
The cabinet exposes coin closures independently of the Maple reports.

## Evidence and limits

[Confidence policy](../../process/CLEAN-ROOM.md). **S** is `official` for
Sammy's operator-visible contract. **D** carries the individual confidence
levels of the [Dreamcast survey](../dc/README.md) and its cited manuals.
An inherited rule is a testable **inference** for Atomiswave, even when
official for Dreamcast. **M** and **F** are `single-source` for MAME and
Flycast respectively. Two citations show agreement where stated. Shared
descriptions of the cartridge and controls do not establish independent
`consensus`. **Choice** marks a proposed model, **unknown** a question in
[§8](#8-known-unknowns). The evidence at the start of a paragraph or table
applies throughout it. Source letters and decimal line numbers refer to
[§9](#9-references). Addresses, register offsets and masks are hexadecimal.
No board, firmware, game or reference emulator was run for this study.

## 1. Board and clocks

**M 10–94, F1 460–510, D processor, Holly and AICA.** The 2002 Sammy
board carries an HD6417091RA SH-4, Sega 315-6267, 315-6232 and 315-6258,
two ROMEO gate arrays, a W129AG clock generator and a rechargeable ML2020.
Use the Dreamcast Holly system bus, TA and PowerVR2 CLX2 model and Yamaha
AICA sound block. The chip markings alone do not establish which ROMEO
drives each cabinet pin. The Sega 837-14624R survey instead lists
HD6417091T, 315-6318A, 315-6232A, 315-6258A and 315-6434, with a different
flash at IC48. Preserve revision in the board recipe.

| Resource | Retail DC | Atomiswave | NAOMI 1 comparison | Basis |
|---|---:|---:|---:|---|
| SH-4 main SDRAM | 16 MiB | 16 MiB | 32 MiB | M 22–56,527–533, F1 |
| Holly texture and frame storage | 8 MiB | 8 MiB | 16 MiB | M 516–521, F1 |
| AICA wave memory | 2 MiB | 2 MiB | 8 MiB | M 22–56,514, F1, F2 114–127 |
| Boot aperture | 2 MiB | 128 KiB | 2 MiB | M 66–82,500–503, F1–2 |
| Device at 00200000 | 128 KiB flash | 128 KiB SRAM | 32 KiB SRAM | M 53,503,807, F1, F3 369–382 |

**Inference.** Two 64 Mbit parts give 16 MiB and five 16 Mbit parts give
another 10 MiB. The split of the latter fits four graphics parts and one
sound part. M labels the entire SH-4 wave window 8 MiB. F masks accesses to
2 MiB. Counting the chips and testing aliases distinguishes these claims.
The two graphics views also address the same cells in the proposed model.

**M 22–73, F1, F7, D [ADR-0060 §2](../../adr/0060-dreamcast-family.md#2-time).**
The board drawing places 13.5 MHz, 33.8688 MHz and 32.768 kHz sources on
the motherboard. This matters when removing the console drive, which
supplies the console's audio reference. Proposed nominal rates follow.

| Edge | Rate | Confidence and consequence |
|---|---:|---|
| SH-4 core, bus, modules | 200, 100, 50 MHz | F7 and D R1 §10. Ratios inherited. U-5900 covers the actual multiplier. DC's 199.5 MHz is inferred from console evidence. |
| G1, G2 | up to 50, 25 MHz | G 160–165, F7. Bus limits, independent of cartridge throughput. |
| Video dot | 27 or 13.5 MHz | D R3 §§3.5.1, 8.4.2. Test against SW-1 and programmed divisors. |
| Audio input, sample | 33.8688 MHz, 44,100 Hz | M and D R6. 768 input clocks per stereo pair. |
| Sound CPU budget | 512 clocks per pair | F comparison in [D sound](../dc/aica.md#arm-clock-and-address-decode). 22.5792 MHz equivalent. U-5250 concerns actual grants. |
| RTC, Maple | 32,768 Hz, 2 or 1 Mbit/s | M and D R3 §§4.2.3, 8.4.1. Maple speed is programmable. |

## 2. SH-4 map and Dreamcast delta

**D R1–3, [SH-4 audit](../dc/sh4.md), M 497–556, F2 48–127,155–245,317–334.**
Use little-endian 16-bit instruction fetches and the existing SH7750 group
model. Reset PC A0000000 reaches physical zero through P2. Translate P0/P3
where enabled, strip the alias bits of P1/P2 and leave P4, caches, TLBs,
store queues, TMU, INTC and DMAC in the processor. The table gives inclusive
physical ranges. A hole in a reference map provides no electrical read value.

| Physical range | Retail DC or common function | Atomiswave contract and evidence |
|---|---|---|
| 00000000–0001FFFF | Start of mask ROM | Boot flash, reads and command writes. M 500–501, F2 55–62,159–168. |
| 00020000–001FFFFF | Rest of 2 MiB ROM | Outside the early boot decode. IC48 upper addresses unresolved, U-5902. |
| 00200000–0021FFFF | Partitioned console flash | Byte-addressable retained RAM. No flash unlock sequence here. M 503,807, F3 379–382. |
| 00220000–005F67FF | Reserved or unassigned | No further base device identified. DC's illegal-access response at 00400000–005F5FFF needs checking, U-5901. |
| 005F6800–005F69FF | Channel 2, sort, bus control and interrupt banks | Same block. Change connected sources, see below. |
| 005F6C00–005F6CFF | Maple host | Same DMA walk. Cabinet endpoints replace retail pads and sockets (§5). |
| 005F7000–005F70FF | GD-ROM alternate status and ATA task file | Cartridge ports (§4). In particular +18 and +80 change meaning. |
| 005F7400–005F74FF | Holly G1 control | Same DMA engine. Readiness, timing and data come from the ROM board. |
| 005F7800–005F78FF | Four G2 DMA channels and waits | AICA, cabinet and optional expansion targets. |
| 005F7C00–005F7CFF | Graphics DMA | Same single graphics subsystem. |
| 005F8000–005F9FFF | CORE, TA, SPG, tables and palette | M 510 and F2 91,204 route the shared block. No AW-only register found (§6). |
| 00600000–006007FF | Console modem | Cabinet I/O at +280 through +28C (§5). Other offsets unresolved. |
| 00700000–00707FFF | Sound registers | Same AICA block. ARM reset at +2C00. |
| 00710000–0071000B | AICA RTC | High, low and write enable at +0, +4, +8. M maps through +0F, F stops at +0B. |
| 00800000–00FFFFFF | Sound window | First 2 MiB fitted. Repeat four times following F2. DC's current board decoder ends at 009FFFFF. |
| 01000000–01FFFFFF | G2 expansion | Optional communication hardware (§7). No base network device. |
| 02000000–03FFFFFF | Area 0 images | Exclude 02000000–023FFFFF. F2 folds the rest. M explicitly mirrors Maple, G1, G2 control, graphics and RTC, with fewer other images. |
| 04000000–047FFFFF, 05000000–057FFFFF | Wide and narrow VRAM | Same 8 MiB. M uses mirror mask 02800000, including +8 MiB and +32 MiB images. DC board code folds +32 MiB only. |
| 08000000–0BFFFFFF | Area 2 | Unassigned in M. |
| 0C000000–0FFFFFFF | Main memory | Four repetitions of 16 MiB. 0D000000 aliases 0C000000, a useful NAOMI discriminator. |
| 10000000–107FFFFF, 10800000–10FFFFFF | Polygon and YUV inputs | 32-byte writes. M explicitly mirrors polygon at 12000000, leaves 12800000 YUV image unclear. |
| 11000000–11FFFFFF, 13000000–13FFFFFF | Direct texture paths | Two 8 MiB views repeated within their 16 MiB windows. Retain path selection for LMMODE0/1 before folding the address. |
| 14000000–17FFFFFF, 18000000–1BFFFFFF | MPX expansion, unassigned | No base target identified in M 543–550. |
| 1C000000–1FFFFFFF | Processor internal | SH-4 translation and access rules apply. |

**D R3 §2.7, G 58–64, M 796–807.** At 005F6900, +04 and +08 latch
normal, external and error causes. Apply the three mask groups at
005F6910/20/30. The highest enabled level 2, 4 or 6 drives IRL code
13, 11 or 9 (INTEVT 3A0, 360 or 320). Clear normal and error causes by
writing ones and deassert external sources at their devices. G1 end is
normal bit 14. It remains distinct from external bit 0 for a drive.
Keep Maple DMA end, TA list ends, render, blanking, audio and G2 events
independent. G1 illegal address, overrun and ROM collision are error bits
12–14 in the inherited model [T1]. Confirm collision behaviour with SRAM
and flash separately (U-5910).

**Choice.** Apply F's area 0 policy and M's explicit area 1 and direct-path
images first. Log unresolved widths, holes, mirror and reset reads
(U-5901). Neither the board survey nor a shared handler establishes bitwise
identity of every revision. There is no evidence here for a second PVR,
a DIMM, a retail lid switch or NAOMI JVS firmware on the base board.

## 3. Firmware and retained data

**M 66–82,500–503,796–856, F1 489–495, F3 285–293,320–326,352–382.**
`awbios` is the BIOS collection. The early IC23 is a byte-mode Macronix
29L001MC flash. The later IC48 is a 4 Mbit A29L004A. The 2 MiB staging
region in M is an archive convention. Its IC48 recipe consumes four
successive 128 KiB pieces at the same destination. Preserve the full input
identity and test the visible slice independently of chip geometry.
F models a protected first half of a 128 KiB device plus a separately
persistent second half. Treat that split as provisional, U-5902.

| Candidate in M 841–850 | Input bytes | SHA-1 |
|---|---:|---|
| Sammy IC23, first listing | 131072 | `b4c1a26bc8906d5275eb28c701dff2b9365bcdfa` |
| Sammy IC23, second listing | 131072 | `33024f9d51c04884c2b44ce146f340e7a857b959` |
| Sega IC48 | 524288 | `5128fe2ddcced77332bdcab691c09958051fa564` |

**M 53,73,503,807 and S pp. 20–23.** The BS62LV1023TC is 128 KiB
(128 K × 8). Sammy explicitly locates credit retention on the motherboard.
M initializes fresh SRAM to zero. Model that as a starting condition only.
Keep boot flash changes, SRAM, RTC phase and any cartridge or module writes
separate. No base 93C46 or universal cartridge save SRAM was identified.
The menu establishes what survives, only a write trace can establish which
bytes hold each setting (U-5903).

**S pp. 10–14,20–23.** Operator tests double as firmware acceptance tests.

1. With SW-2 on at power-up enter the system menu. With it off start normally.
   Test press and release also opens the menu except on an error screen.
   Test advances with wrap and Service selects. When entered by SW-2, a
   short P1 Start advances and a hold over one second selects.
2. Exercise colour, crosshatch, live I/O, sound and sequential RAM tests.
   Returning from the menu abandons a running game. Menu availability and
   I/O screens can depend on the cartridge. Menu entry without a cartridge
   is unverified (U-5904).
3. Coin settings include free play and common or individual chutes. Saving
   changed coin settings clears credits. Configuration separates area
   (Japan, North America, Europe, others), supported languages, attract
   sound, mono/stereo and volume 0–15. Area is distinct from SW-1.
   Network play can restrict clock setting.
4. Check credits and bookkeeping after a power cycle. Eight-digit counts
   wrap with an overflow indication. Compare high-score, credit, bookkeeping
   and all-clear operations from identical starting states, including cancel.
   Let the firmware implement these policies.

## 4. Cartridge and G1

### Physical population and logical addresses

**M 97–320, C 89–127, M 1008–1019,1056–1096.** The SH-4 programs a
streaming device. Socket labels, offsets in an assembled dump, the
cartridge's local byte addresses and the SH-4 DMA destination are four
different things. Neither missing sockets nor mirrors justify compacting
the archive.

| Board | Population | Address interpretation |
|---|---|---|
| Type 1 AM3AGB-04 | XC9536, 8 MiB program flash at IC18, up to eight 16 MiB mask parts | Program at zero. The upper half of the first 16 MiB may reflect flash or select IC10. IC11 starts at 01000000. Check the last socket and overlap per population (U-5911). |
| Type 2 AM3ALW-02 | XCR3128XL, FMEM1/2 positions for 8 MiB flash, up to twelve 32 MiB masks | Each flash occupies a 16 MiB mirrored slot where fitted. In a 128 MiB bank the three data slots start at 02000000, 04000000 and 06000000. Four banks address groups of three. |
| Type 3 Sega 171-8355A | XC9536 with up to eight 16 MiB MirrorFlash parts | Consecutive 16 MiB slots from zero, in U3, U1, U4, U2, U15, U17, U14, U16 order. Some sets occupy less. |
| Development SYSTEMX 3MODE Rev.B | Relay board, XC9536XL, Spartan-II, configuration PROM, IC12–27 flash | Sixteen 8 MiB slots. A prototype can require a different complete recipe from its retail parent. |

**Example (M 1008–1019,1081–1096).** In `dolphin`, 8 MiB at zero and
five 16 MiB loads at 16 through 80 MiB occupy a 128 MiB region with zero
fill. `ngbc` uses FF fill over 320 MiB. Its seven data loads start at 32,
64, 96, 160, 192, 224 and 288 MiB. A read of slot one in bank two reaches
288 MiB. This checks bank stride without confusing the gaps with extra
files. Archive fill is distinct from a measured floating-bus response.

### Device ports

**M 506, C 10–90,135–157,284–397, F4 170–232.** Use the low halfword
of each four-byte register slot (address base 005F7000). F and C share
the same underlying description. Offset writes select the next source
immediately. A half-write must preserve the other half. At reset start
with selectors, bank and stream position cleared.

| Offset | Access | Meaning |
|---|---|---|
| 00, 04 | W | Low and high halves of the program word address. An increment of one addresses two bytes. |
| 0C | W | Record number relative to the data area. Each directory entry spans 64 bytes. Transfer length can cross records. |
| 10 | W | Index of the record that locates the start of file data. The position field starts eight bytes into that record. The write selects the file stream again. |
| 14, 18 | W | Low and high halves of a word displacement from the file-data origin. Re-evaluate the selected file stream. |
| 80 | R/W | PIO word at the program address latch. The references leave the latch stationary. On Type 2 a write at word index 007FFFFF selects bank 0–3 with bits 1–0. |

**C 297–397.** Program DMA begins at twice the latched index. Record DMA
starts at the data-area base plus 64 bytes per index. File DMA adds the
record's byte displacement and twice the file offset to that base. Apply
the bank to the data space, keeping the program socket fixed. The reference
bounds the local file position to 27 bits. A DMA advance moves the stream,
leaving the programmed halves available for a later access. The bank enters the
position at the selector write, so a bank change moves the stream only at the
next selection. PIO applies the bank of the read. Test a new
selector between bursts, a bank change before reselect, end of populated
storage, absent FMEM2 and a half-written pair (U-5911). The reference
read path for PIO differs from the protected DMA path. Treat them as
separate transactions even when both refer to the same socket. On a
protected board the file position of a record passes through the board
logic too, like a DMA word (C 350–377, `single-source`).

### Boot and protection boundary

**C 26–32, M 122–126,205–208,864–877, F4 415–461, F5 637–645.**
The board logic and program belong together. The references describe
address-dependent 16-bit data transformation with cartridge-specific
key selection, bit permutations and substitution tables. Keep socket bytes
immutable and associate the correct protection device with its board.
A key table used by a reference implementation does not prove a separate
key ROM socket. C states that the cartridge CPLD supplies the 8-bit key.

Owner's decision, 2026-12-31: TopEmu handles this board logic as the
established emulators do. The transform tables are facts of the chip and are
in `crates/top-arcade-atomiswave/src/protection.rs`, which describes them in
our own words. The key of each cartridge is a fact of its CPLD and is in the
recipe of the set, next to the ROM hashes that identify it. Both carry their
citation, as the Neo Geo cartridges do (ADR-0021). There is no key search, no
default key, no patched program and no ROM byte in the repository. This
replaces the earlier rule, which kept keys and tables out.

**C 26–32.** The board adds up the restored program bytes, each with its
nibbles exchanged. The low eight bits must equal the key. The first 256 bytes
are outside the sum. The range is the one that the header names. `observed`:
the rule holds for 34 dumps with the key that both C with M, and F, give for
them. TopEmu checks it once at load and refuses the set when it fails. On the
board the same sum opens the data ROMs (U-5913).

The catalogue holds the 34 sets whose socket layout and key are the same in
both references and whose dump passes that check. `mirstad` and `prem11` are
not in it, because no dump was at hand to check. `xtrmhnt2` is in it, but it
is refused: it needs the network board.

The early header occupies the first 256 bytes. F recognizes a System X
application and reads the following fields from the program stream.
Offsets are derived from F4's layout. Its general NAOMI metadata container
does not establish an identical on-media format.

| Offset | Bytes | Interpretation |
|---|---:|---|
| 00, 10, 30 | 16, 32, 32 | Board identifier, vendor and title fields |
| 50, 54, 56 | 4, 2, 2 | Year, month and day |
| 58 | 4 | Start of the data area, in cartridge bytes (`observed`) |
| 60, 68 | 4 each | Offset and length of the program (`observed`) |
| 64, 6C | 4 each | Game and test entry addresses |

**C 26–32, S p. 13.** The cartridge account distinguishes the header
from a ROMEO program-transfer checksum. Sammy states a ROM failure prevents
launch. That leaves the exact order of firmware diagnostics and rejection
unsettled (U-5904). Capture reset, header request, subsequent DMA, completion
and the firmware's own branch or error screen. Never set PC from a host
parser, replace a failed check with success or patch out the startup delay.
Cartridge identity is distinct from a save device. M 864–866
reports individual customer data on some Japanese network cartridges and
an empty field on export examples. Preserve the hash of each verified input.

**C 79–90,306–310 and F4 224–228.** A writable port and populated flash
make writes plausible. Both models leave general programming unfinished.
There is no evidence here of a routine cartridge SRAM save, or of which
flash sectors normal gameplay changes. Preserve write observations and
separate any demonstrated overlay by chip and input digest (U-5912).

### Host controller and time

**D R3 §§2.6.3,8.4.1, G 7–27,48–64,117–235, F6 118–205, T1.** At
005F7400 the inherited Holly channel uses the following offsets.

| Offset | Field | Contract |
|---|---|---|
| 04, 08 | GDSTAR, GDLEN | RAM destination, byte count. Aligned work uses 32-byte units. |
| 0C, 14, 18 | GDDIR, GDEN, GDST | Direction 1 to RAM, enable, start/busy. Start when enabled and idle. |
| 80/84, 88/8C, 90/94 | G1RRC/RWC, FRC/FWC, CRC/CWC | ROM, flash, device read/write cycle controls. |
| A0/A4, B0/B4 | G1GDRC/GDWC, G1SYSM/G1CRDYC | Transfer timing, system mode and ready control. G accepts writes without modelling their cost. |
| B8 | GDAPRO | Allowed main-memory interval. Check before committing a unit. |
| F4, F8 | GDSTARD, GDLEND | Current destination and bytes transferred. F advances both, G returns zero. |

**Choice, U-5910.** Prefer F's progress and cancellation behaviour. On
accepted start capture the target and length and request cartridge data.
Commit eligible units on the board timeline. Advance both cursors, then
clear busy and signal normal completion after the last unit. Disabling a
busy channel cancels future work. Do not silently turn a reverse request
into a cartridge read. Qualify zero length, partial tails, aborted units,
protection errors, G1 contention, PIO waits and ready-line behaviour.

G performs the copy up front and delays completion by 50 ns/byte
(20 MB/s). F budgets 27 core clocks/byte for Atomiswave and schedules
chunks up to 1024 bytes. At 200 MHz that is about 7.41 MB/s, or 864 clocks
per 32 bytes. Neither is a bus capture. The 100 MB/s wire ceiling and
the console drive's service time are poor substitutes. Use the F rate as
a comparison point. Exposing progress every 32 bytes instead of every
1024 is a hypothesis to test, especially for software polling F8.

## 5. JAMMA, Maple and direct I/O

**S pp. 5–7,10–12, M 435–494,642–758,810–836, F8 39–144, F9 102–122.**
A direct JAMMA edge feeds board logic. Two controller-function responses
on Maple ports 0 and 1 carry the normal digital panel. Coins arrive via
a separate G2 read. External counters and lockouts have dedicated output
pins. This describes the observed software interface. No reviewed schematic
assigns all signals to particular gate-array pins (U-5920).

| Signal | JAMMA P1 / P2 | Guest observation (bit numbers decimal) |
|---|---|---|
| Start | 17 / U | Controller bit 3 |
| Up, down, left, right | 18–21 / V,W,X,Y | Bits 4,5,6,7 |
| Push 1, 2, 3 | 22–24 / Z,a,b | Bits 2,1,0 |
| Push 4, 5 | 25,26 / c,d | Bits 10,9 |
| Service, Test | R,15 shared | Port 0 bits 13,14. M also models Service on port 1. |
| Tilt | S | Pin documented, report path unresolved |
| Coin A, B | 16 / T | 00600280 bits 0,1 |
| Coin meters | 8 / J | Candidate output bits 0,1 at 00600288 |
| Lockouts | 9 / K | Candidate output bits 2,3 at 00600288 |

**D [Maple](../dc/maple.md) §§Host and DMA, Commands and replies,
Controllers, M 642–704, F10 217–242.** Program MDSTAR (+04), trigger,
enable and start (+10/+14/+18) in the Maple block. Holly fetches the
descriptor, selects the port, transmits, waits and places a reply or
timeout in RAM. Device request 1 normally returns status 5. Get Condition
9 for FT0 returns 8, the function word, an active-low LE 16-bit switch
mask and six analogue bytes. Preserve transport byte order separately
from button numbering. Pressing P1 Push 1 and Push 5 alone changes an
idle FFFF mask to FDFB. Coin A alone leaves that mask unchanged.

F10 advertises six axes, with the first two centred in its AW pad path.
M exposes an extra bit 8 as button six. Sammy specifies five on JAMMA.
Leave bit 8 released on this harness. Record identification bytes, timing,
axis values, Test/Service replication and Tilt before claiming a complete
bridge model (U-5920). Keep the DC wire-timing question U-5271 separate.

**M 435–494,700–716, F8 39–144.** The following offsets are relative to
00600000. Implement them independently of Maple DMA completion.

| Offset | Access | Model and limits |
|---|---|---|
| 280 | R | Bits 0–3 are active-low chutes 1–4. The last two belong to the extension. Both low base inputs at boot are associated with skipping a RAM check. F forces this once and limits pulses. Neither shortcut is a cabinet rule. |
| 284 | R/W | Bits 5–4 and 7–6 describe ports 2 and 3. Candidate codes 0 controller, 1 gun, 2 or 3 mouse. F echoes the high nibble. M allows an external input to change readback. |
| 288 | W, read uncertain | Base meter and lockout mapping above is a lead in M's notes. F ignores writes. Neither settles output polarity or readback. |
| 28C | R/W candidate | Expansion parallel output. Four-player meters/lockouts in M's account, lamps or wheel direction and force in F. Decode by wiring. |

**Choice, U-5921–5922.** Retain output latches and timestamp transitions.
Distinguish a switch level from a firmware credit and a meter edge. Never
increment the same meter on every poll. Leave physical actuation disconnected
during verification.

## 6. Picture and sound

**S pp. 5–7, D R3 §§3.4–3.6,8.4.2, M 69,509–521.** SW-1 off selects
15 kHz cabinet RGB, JAMMA 12/N/13 with sync P and ground 14. On selects
31 kHz VGA on the 15-pin connector. The manual specifies monitor selection.
It does not settle concurrent outputs or how the CPU reads the switch.
Retail DC senses cable codes at PDTRA FF800030 bits 9–8. F11 29–50,143–146
uses cable emulation for the non-NAOMI path. Do not equate that with
measured DIP wiring (U-5905).

**D [PVR2](../dc/pvr2.md), T2.** Start with the shared 32-bit register
table. Check ID/+00, revision/+04 and SOFTRESET/+08 against DC's
17FD11DB, 0011 and 7. These are comparison values. TA_LIST_INIT/+144
initializes list allocation. Parameter and region bases live at +020 and
+02C. Feed 32-byte store-queue or DMA bursts, including paired parameters.
Keep the five list-end events distinct. STARTRENDER/+014 consumes the
region and object lists in 32 × 32 tiles. Compare the bytes written back
through both framebuffer and texture paths, including equal-depth alpha,
modifier volumes, palette, VQ, YUV and scaling. Fog table, object pointers
and palette begin at +200, +600 and +1000. No specific AW replacement
for these registers emerged from M or F2. Verify reset values per board
(U-5901). Preserve shared precision and duration questions U-5223, U-5228.

**D R3 §§3.5.1,8.4.2.** FB_R_CTRL/+044 bit 23 selects full or half dot
rate. Use SPG_CONTROL/+0D0 and SPG_LOAD/+0D8, adding one to horizontal
and vertical count fields. With 858 × 525 timing, 27 MHz gives 31.469 kHz
and 59.94 progressive frames/s. At half rate with interlace the result
is 15.734 kHz and 59.94 fields/s. These are examples. Respect blanking,
line interrupts, field parity and mid-run changes. A cabinet rotation such
as `blokpong` (M 1539) is a presentation property.

**D [AICA](../dc/aica.md) §§Register audit through DSP steps, M 22–73,
512–514.** The SH-4 can upload an ARM program over G2 with ARMRST bit 0
set and release it at wave address zero. Use little-endian ARM7DI (ARMv3),
with its own register base 00800000. Keep ARM FIQ service, three timers
and SH-4 interrupt status separate. There are 64 playback slots at stride
80 supporting PCM16, PCM8 and Yamaha ADPCM. Pitch, loops, envelopes, LFO,
filter, direct pan and effect sends feed a mixer and a 128-step DSP per
sample. The ring shares wave memory. Silence the absent disc input only.
Keep DMA at +2880–288C, interrupt groups at +2890–28BC, reset at +2C00
and the separate SH-4 RTC. Check shared uncertainties U-5250, U-5253, U-5259.

**S pp. 5–7,13,20, M 53–59,84–91, W.** The inventory includes PCM1725U
DAC, NJM2100 and TA8210AH amplifier. JAMMA 10/L is the mono speaker
pair, 11/M audio out and ground. CN3 pins 1/3 and 5/7 are left and right
speaker pairs. Sammy excludes simultaneous use of the mono and stereo
speaker connections. RCA sockets are an adaptation in W. Do not assume
line-level RCA on the stock board. Test firmware mono and stereo separately
from physical routing using the left, right, centre and stop tests. Capture
pre-DAC pairs first. Analogue mixing and gain remain U-5930.

## 7. Expansion slots and communications

**S pp. 4,6–8,20–23, M 93–94,323–416.** The system has a cartridge
connector and two expansion positions for control and communications
hardware. Identify the installed module independently of game revision.
Keep the following cases separate.

| Cabinet | Evidence | Behaviour to reproduce |
|---|---|---|
| Four players | M 706–758,829–836,1530, F12 282–305 | `ggisuka` adds controllers on ports 2/3 and coins on bits 2/3 of 280. M reads zero for extension ID. Verify CN304 output and `dirtypig` wiring. |
| Wheel and pedals | M 760–819,1527,1537, F8 115–138, F12 285–296 | M groups two triples of steering, gas and brake on port 1. F keeps base digital controls and assigns axes to ports 2/3. Prefer F for initial comparison. Verify centre, full travel, polarity, dead zones, lamp and motor commands on `maxspeed` and `ftspeed`. |
| Light guns | M 398–416,478–490, F12 306–317 | AM3AGT-02 joins the I/O module via CN1. CN2/3 carry P2 optical/trigger and pump, CN4/5 P1. F adds guns on ports 2/3. Separate trigger, pump, offscreen and timed optical pulse. Compare the SPG latch at both scan rates. |
| Trackball | F12 318–330, M 458–463 | Mouse-style extension for `basschal`, paired relative input for `waidrive`. Verify polarity, accumulator width and consumption on poll. |
| Modem and link | S pp. 6–7,20–23, W | SRL is a male DE-9 with RXD2/TXD2 on 2/3, DTR on 4, ground 5 and RTS/CTS on 7/8. CN3 also has TXD/RXD on 2/4. The menu distinguishes board communication from network settings. W reports 56K modem support. No confirmed protocol or universal link cable follows. |
| Sammy AW-NET | M 370–395 | AM3AJG-01 SAMLAN Rev D has 315-6310, RTL8139CL+, RJ45, 25 MHz and L46R (93C46-compatible, 128 bytes). Check the bridge against DC broadband research before reusing its map. |
| Sega network board | M 323–367,558–600,634–640,1553 | 837-14508R carries SH-3 DSP HD6417710, FPGA, 8 MiB SDRAM, 4 MiB boot flash, 16 MiB buffer flash, I²C EEPROM, PIC socket and RTL8201 PHY. The survey reports `xtrmhnt2` requires the board even offline. |

**M 558–600, single-source.** For the Sega board investigate the G2 ID
window at 01000000, host interrupt lines and mask at +20/+24/+28,
possible reset and ready at +2C/+30 and shared RAM starting at 01010000.
On the SH-3 side compare boot at zero, SDRAM at 0C000000, buffer at
10000000 and FPGA control at 16000000 with shared RAM at +2000–7FFF.
M's host implementation substitutes software-specific results. It provides
no reliable handshake timing. Require actual device exchanges before
claiming support. Board present, cable connected and service reachable are
three different states (U-5931–5932).

### Behaviour and quirks

1. **Cold boot matters.** A first coin sample can change POST. A forced
   coin level or delay patch invalidates a boot comparison (M 435–447,
   868–877, F8 49–82).
2. **Select by transaction.** A program word, directory entry and file
   displacement have different units. DMA completion must leave the PIO
   latch testable (C 284–397).
3. **Maple and coin edges are independent.** A timeout on one port does
   not erase a cabinet chute sample (inference from M 435–473,642–716).
4. **Identical capacity does not imply identical decode.** Probe wave RAM
   through both CPUs and texture RAM through both views (M 514–521, F2,
   D R3 §2.4).
5. **Audio has two controls.** A saved volume and audio mode coexist with
   a physical volume control and mutually exclusive speaker connections
   (S pp. 5–7,20).
6. **Optional hardware can be mandatory for a cabinet.** Distinguish a
   missing network module from an offline one (M 326–331).

## 8. Known unknowns

The following records cover board-specific gaps. Shared SH-4, rendering,
AICA and transport uncertainties stay with the [Dreamcast research](../dc/README.md).

- [U-5900](../../unknowns/U-5900-atomiswave-clocks.md) — Clock generator ratios.
- [U-5901](../../unknowns/U-5901-atomiswave-decode.md) — Address images and reset reads.
- [U-5902](../../unknowns/U-5902-atomiswave-boot-flash.md) — Boot flash decoding and persistence.
- [U-5903](../../unknowns/U-5903-atomiswave-retention.md) — Ownership of retained settings.
- [U-5904](../../unknowns/U-5904-atomiswave-post.md) — Firmware entry and failure order.
- [U-5905](../../unknowns/U-5905-atomiswave-switches.md) — Switch sampling and video routing.
- [U-5910](../../unknowns/U-5910-atomiswave-g1-timing.md) — G1 transfer visibility.
- [U-5911](../../unknowns/U-5911-atomiswave-cart-banks.md) — Bank and socket boundaries.
- [U-5912](../../unknowns/U-5912-atomiswave-cart-writes.md) — Cartridge write capability.
- [U-5913](../../unknowns/U-5913-atomiswave-data-gate.md) — When the program checksum opens the data ROMs.
- [U-5920](../../unknowns/U-5920-atomiswave-maple-bridge.md) — JAMMA bridge replies.
- [U-5921](../../unknowns/U-5921-atomiswave-coin-outputs.md) — Meters, lockouts and chute levels.
- [U-5922](../../unknowns/U-5922-atomiswave-extension.md) — Expansion ID and control reports.
- [U-5930](../../unknowns/U-5930-atomiswave-audio.md) — Analogue audio path.
- [U-5931](../../unknowns/U-5931-atomiswave-communications.md) — Serial, link and AW-NET selection.
- [U-5932](../../unknowns/U-5932-atomiswave-sega-network.md) — Sega communication board startup.

## 9. References

Paths below are relative to the linked revision. The line numbers in the
text refer to these files. References describe observations and contracts,
with no imported implementation or lookup data.

- **S** — Sammy Corporation, [*Atomiswave System Board Instruction Manual*](https://wiki.arcadeotaku.com/images/9/9e/Atomiswave_manual.pdf),
  first edition, 1 December 2002. Printed pp. 4–8,10–14,20–23 (PDF page
  number is printed page plus two). Operator and connector evidence.
- **W** — Arcade Otaku, [Sammy Atomiswave, revision 15443](https://wiki.arcadeotaku.com/index.php?title=Sammy_Atomiswave&oldid=15443),
  technical specifications, JAMMA Harness, Monitor Res and link to stereo
  RCA modification. `single-source`, secondary.
- **D** — [Dreamcast references R1–R7, R11, R17](../dc/README.md#references),
  including Sega *Dreamcast / Dev.Box System Architecture*, 2 September
  1999, chapters 2–5 and 8. See the [SH-4](../dc/sh4.md), [pixel](../dc/pvr2.md),
  [sound](../dc/aica.md) and [Maple](../dc/maple.md) evidence reviews.
- **M, C, G** — MAME contributors, [7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/sega),
  under `src/mame/sega/`. **M** `dc_atomiswave.cpp:10–416,435–609,634–877,881–1557`
  (Guru PCB survey, map, input profiles, set declarations). **C**
  `awboard.cpp:8–159,284–397` (Cah4e3's cartridge description and interface
  behaviour). **G** `naomig1.cpp:7–27,48–64,117–241` (shared G1 model).
- **F** — Flycast contributors, [6c97987589022eb883dcdc02c02ed69f1c44d247](https://github.com/flyinghead/flycast/tree/6c97987589022eb883dcdc02c02ed69f1c44d247/core),
  under `core/`. Numbered entries below.
- **T** — [TopEmu d79af118325487d6eec73b6ed0bfba3e159c77a5](https://github.com/Tower-of-Power/topemu/tree/d79af118325487d6eec73b6ed0bfba3e159c77a5/crates),
  implementation comparison only. **T1** `top-dc/src/map.rs:8–132`,
  `top-dc/src/board/access.rs:11–27`, `top-holly/src/sb.rs:39–64,156–205`,
  `top-holly/src/bus_dma.rs:13–65,172–181,401–405`. **T2**
  `top-holly/src/core_regs.rs:5–41,82–146,213–275` and
  `top-holly/src/vram.rs:5–32,47–70`.

| Ref | Flycast file and lines | Subject |
|---|---|---|
| F1 | `emulator.cpp:460–510` | System capacities and masks |
| F2 | `hw/holly/sb_mem.cpp:48–127,155–245,317–334` | Area 0, mirrors and wave RAM |
| F3 | `hw/flashrom/nvmem.cpp:285–293,320–326,352–382` | Persistent devices |
| F4 | `hw/naomi/awcartridge.cpp:16–93,170–232,363–425,410–487` | Ports, metadata and stream state |
| F5 | `hw/naomi/naomi_cart.cpp:637–645,769–772` | Platform identification |
| F6 | `hw/naomi/naomi.cpp:118–205` | DMA scheduling and abort |
| F7 | `build.h:118–122` | Clock model |
| F8 | `hw/naomi/atomiswave.cpp:34–144` | Cabinet registers and comparison shortcuts |
| F9 | `hw/maple/maple_devs.h:102–122` | Input assignments |
| F10 | `hw/maple/maple_devs.cpp:217–242,1418–1426` | Controller and gun |
| F11 | `hw/sh4/modules/bsc.cpp:24–50,143–146` | Port selection |
| F12 | `hw/maple/maple_cfg.cpp:282–330` | Peripheral population |
