<!-- SPDX-License-Identifier: MPL-2.0 -->
# PlayStation hardware in arcade cabinets

2026-12-29 · [Implementation plan and reuse audit](plan.md) ·
[Arcade family](../../adr/0075-arcade-family.md) · [Retail PSX](../psx/README.md)

A common test program can exercise the R3000A-compatible core, GTE, MDEC
and GPU on all these machines. **The first fetch, the first coin and the
first sound command distinguish the boards.** Namco boots from the game
program and lets a second processor see the panel. Capcom boots a Sony
board with vendor firmware, reads switches directly and interrupts a Z80.
Konami GV needs a SCSI initiator even though its memory sizes match a
console. A System 573 can boot entirely from flash.

This study covers original System 11, System 12, selected Sony ZN-1 and
ZN-2 configurations, Konami GV and System 573. Namco System 246 and 256
start from PlayStation 2 hardware (P2). They need a separate study.
The selection below does not establish support for all Sony CPU boards,
Konami Twinkle, links or every peripheral sold with a cabinet.

## Evidence and limits

[Knowledge policy](../../process/CLEAN-ROOM.md). Letters with decimal
line ranges point to the [references](#9-references). A citation at the
start of a paragraph or table covers its contents. **P** retains its
individual confidence levels for retail hardware. Transferring a retail
rule to a related part is an **inference**. **G**, **K** and **H** are
`single-source` community documentation or homebrew observations.
All MAME evidence, including the PCB surveys, is **single-source (MAME)**.
Repeated claims from the same project or collaborating researchers do
not establish independent consensus. A configured rate, delay, memory
size or gain is evidence about a comparison model. A parts list can
contradict it. **Choice** denotes a proposed comparison rule.
**Unknown** refers to the [ledger](#8-known-unknowns). No board,
executable, firmware or reference emulator was run. No compatibility or
performance result is claimed.

Addresses are hexadecimal physical byte addresses unless marked otherwise.
Ranges include both ends. D0 is the least significant bit. Memory sizes
describe fitted or modelled storage separately from bus windows. A socket
region can include unpopulated space.

## 1. Board and clock comparison

| Board and example | CPU input → proposed system MHz | Main / video MiB | Sound and local storage | Startup and expansion | Evidence |
|---|---|---|---|---|---|
| Retail NTSC PSX | 67.7376 → 33.8688 | 2 / 1 visible | SPU, 512 KiB | 512 KiB firmware, Sony CD controller | P §§1.1–1.9 |
| System 11, Tekken / Tekken 2 | 67.7376 → 33.8688 | 4 / 2 | C76 and C352, wave ROM | Game program, ROM8 windows, parallel EEPROM | N 30–42,75–131,206–254,742–819,1674–1694 |
| System 12, Tekken 3 | 100 → 50* | 4 / 2, COH-716 16 / 2 | H8/3002 and C352, wave ROM | Game program, banked reads and DMA5 | S 62–75,850–895,1118–1218,3128–3148 |
| ZN-1, COH-1000C / 1002C | 67.7376 → 33.8688 | 4 / 1 or 2 | SPU, 512 KiB plus Z80/QSound when populated | Vendor BIOS, country and game ROMs | Z 75–139,304–405,566–631 |
| ZN-2, COH-3002C | 100 → 50* | 4 / 2 | SPU, 512 KiB plus Z80/QSound | Different BIOS, same Capcom windows | Z 92–127,419–469,578–631,6070–6088 |
| Taito FX-1A / B, other ZN-1 | 67.7376 → 33.8688 | 4 / 1 or 2 on variants below | SPU, 512 KiB and vendor-specific boards | Vendor BIOS, different overlays | Z 862–1055,1527–1587,2450–2506,2776–2851 |
| Konami GV, Baby Phoenix | 67.7376 → 33.8688 | 2 / 1 | SPU, 512 KiB and drive audio | BIOS, SCSI CD and 93C46 | V 52–153,585–627,1312–1336 |
| Konami System 573 | 67.7376 → 33.8688 | 4 / 2 | SPU, 512 KiB, external audio, optional MPEG | BIOS, flash, two card selects, optional ATAPI | K 45–93,113–135, D 215–241,2543–2620 |

**Clock inference (*)** — P §1.4 and C give the retail divide by two
and serial clock relationship. S 850–877 and Z 419–469 identify 100 MHz
sources with CXD8661R. S 1118–1168 and Z 92–123 also use half that input
on the GPU side. Use 50 MHz as a provisional system clock. No source
here establishes the proposed 45.1584 MHz (four thirds of retail) on
COH-700. C's interpreter budgets a step per four input clocks, including
on the retail parts. That is insufficient evidence for the internal CPU
divider or bus throughput. Measure CPU, timer, video and DMA independently
(U-5980). Do not scale SPU pitch or beam speed with instruction issue.

**P §§1.3–1.6, N 744–797, S 1159–1168, Z 102–123, V 608–627,
D 2582–2601.** The nominal NTSC video reference is 53.693175 MHz.
Display programming selects dots every 10, 8, 7, 5 or 4 video clocks.
Use the [console timing choice](../../adr/0053-playstation-family.md)
of 15,625 video clocks per 9,856 retail system clocks (about 53.693182
MHz) for initial comparisons, including alternating interlaced fields. Count
blanking edges for timers even if scanout is disabled. A populated
standard SPU takes 33.8688 MHz and emits one stereo pair per 768 clocks.
Neither Namco comparison instantiates this audio path. There is no basis
here for automatically doubling SPU RAM on the faster boards.

**Reuse priority (engineering assessment).** GV has the closest memory
geometry. ZN-1 with one video bank has the smallest Capcom GPU delta.
System 11 shares the standard CPU rate and avoids an optical drive. These
three, two-bank ZN including ZN-2 and FX-1A all have substantial PSX
silicon reuse. Cabinet cost differs sharply. System 11 needs the C76
even for ordinary controls. FX-1B adds a sound computer, System 12 adds
a faster bus, H8 and DMA source logic, and digital 573 adds writable
media, cassette and programmable audio hardware.

## 2. Shared bus and graphics

**P §§1.1–1.6,1.8–1.11, C.** Reset at `BFC00000` fetches physical
`1FC00000`. Check KSEG0 cached and KSEG1 uncached views before physical
decode. Preserve branch and load delays, instruction-cache isolation,
COP2 command stalls, GTE flags and MDEC block order. The shared core
is little endian. Keep byte enables on partial stores, including when
a wide instruction reaches two narrow peripherals.

| Physical address | Interface and ownership |
|---|---|
| `00000000` upward | Enabled main RAM banks. Retail firmware normally mirrors 2 MiB over 8 MiB. Check the programmed window separately from installed capacity. |
| `1F000000–1F7FFFFF` | Expansion 1. Board decode below, including bank strobes on writes to readable ROM. |
| `1F800000–1F8003FF` | Scratchpad, with retail segment restrictions. |
| `1F801000–1F801023`, `1F801060` | Expansion bases, delays, sizes and RAM configuration. |
| `1F801040`, `1F801050` | SIO0 and SIO1. Follow the attached pins even when the retail pads are absent. |
| `1F801070/74` | Interrupt latch and mask. Clear selected latch bits by writing zero. Separately clear the source. |
| `1F801080–1F8010FF` | DMA base, block and control at stride 10 hex, priority at `10F0`, interrupt at `10F4`. |
| `1F801100/1110/1120` | Count, mode and target. Timer 0 can count dots, 1 horizontal blanks, 2 system clocks divided by eight. |
| `1F801800–1F801803` | Retail CD ports. No substitute for an expansion controller. |
| `1F801810/14`, `1F801820/24` | GPU data and control/status, MDEC data and control/status. |
| `1F801C00–1F801FFF` | SPU aperture where present. |
| `1F802000`, `1FA00000–1FBFFFFF` | Expansion 2 and 3. Check board selects before applying retail defaults. |
| `1FC00000–1FFFFFFF` | Up to 4 MiB of program space in C. Selected span and actual device length determine repeats. |

**P §1.8, S 1159–1166, V 585–605, K 115–125,488–504.** DMA0 feeds
MDEC and DMA1 drains it. DMA2 serves GPU transfers including linked
lists. DMA6 constructs reverse links. DMA4 serves an installed SPU.
DMA3 and IRQ2 belong to the retail CD subsystem. DMA5 has different
sources on System 12, GV and 573. IRQ10 belongs to the external line on
both Konami systems. DMA completion (IRQ3), peripheral IRQ and data
availability are different events. A last GPU word can arrive before its
primitive finishes ([retail regression](../psx/plan.md#51-firmware-drawing-list-v11-4301)).

**G 120–130,372–400,442,682,801–820,917–951 and M 62–69,459–481,
3116–3134,3166–3190,3265–3299,3385–3402.** One bank is 1024 × 512
16-bit cells. A populated second bank extends Y to 1023. Preserve raw
cells for texture reads, masking, transfers, display and readback.

1. CXD8514Q (v0) has one bank. CXD8538Q (v1) reports version 1 and
   appears to use GP1(20) for memory configuration. M puts the drawing
   area and display Y field at bit 12 on v1, versus bit 10 on v2.
   Horizontal reversal, texture selection, shading and cache need
   separate v1 tests (U-5981).
2. On CXD8561 variants (v2), GP1(09).0 enables the high texture page
   selected by GP0(E1).11. A CLUT row has ten bits. M models fitted
   rows and ten-bit transfers while ignoring GP1(09). K 2283–2286
   reports a second-bank POST difference. Test each operation with
   the bit both ways (U-5982). Retail missing-bank behaviour stays in
   [U-4528](../../unknowns/U-4528-psx-gpu-retail-bank.md).
3. CXD8654Q (v2b) looks compatible at command level. Start from v2 for
   comparisons and qualify revision and busy timing independently
   (U-5980, U-5982). Never infer a larger polygon limit from more rows.

## 3. Namco System 11

**N 30–61,75–145,206–254,742–825,1674–1694, Z 348 and B.** The GP-11
COH-100 pairs CXD8530A/B with CXD8538Q. GP-13 COH-110 pairs CXD8530C
with CXD8561Q. Eight 512 KiB main parts fit the 4 MiB comparison.
Use 2 MiB logical video memory in both profiles. Some capacity labels
in the drawing conflict with that geometry. The survey even labels a
Sony part as an SPU on GP-11. It supplies no working Sony sound map or
512 KiB sound store there (U-5990). The first Tekken reportedly exhibits
graphics errors on the replacement CPU board.

**Reset.** Treat `sys11` as a platform description. The examined set
defines a 4 MiB main program region, a 16 MiB data region, a separate
sound program and samples. The C76 has 16 KiB internal firmware (B).
There is no common retail-style `sys11` boot image dependency in this
evidence. The reset window and the parallel data sockets serve different
reads. Distinguish the motherboard flash from the removable data board.

| PSX address | Function (N 540–685,712–728) |
|---|---|
| `1F000000–1F7FFFFF` | Eight independently selected 1 MiB read windows. Comparison reset selects page zero in all eight. |
| `1FA10020–1FA1002F` | Eight halfword selectors. ROM8 takes page bits 3–2 from D7–6 and bits 1–0 from D1–0. |
| `1F080000/02` | ROM8(64) extra write select. Comparison uses D7–6 above D2–0 on subsequent bank writes, with the upper page bit inverted by the second address. U-5991. |
| `1FA04000–1FA0FFFF` | Shared halfwords with C76. Only the first 32 KiB have a matching visible span on the MCU in N. |
| `1FA20000–1FA2001F` | KEYCUS when fitted. Identify the socket variant independently of the CPU PCB. |
| `1FA30000–1FA30FFF` | AT28C16, 2048 bytes on even addresses. |
| `1F780000–1F78000F`, `1F788000/02` | Optional gun reads, active-low lamp/recoil outputs and acquisition strobe. |

**N 118–130,671–685,732–782,891–1002.** C76 is a Mitsubishi
M37702-family device. It sees switch contacts at `1002`, player inputs
at `1004/1006` and extra controls at `1000`, C352 at `2000–2FFF`,
shared memory at `4000–BFFF`, and the sound program at `080000`
with further images starting at `200000` and `280000`. The PSX exchanges
commands and reports through RAM. Run the MCU to observe the polling
and publication times. In the baseline active-low panel D0–3 are right,
left, down, up. Start is D7. Switch D5/D4 take coin 1/2, D7/D6 service
and test. The four-button fighting harness uses ADC inputs for two
P1 contacts and the extra port for P2. The two 60 Hz interrupt sources
in N are provisional (U-5992). The H8 listed at N 415 belongs to
additional hardware, separate from the C76.

**N 30–61,148–164,800–825.** The survey lists no protection device
for the original Tekken, C406 for Tekken 2 and C409 for Soul Edge. A
configured device in the comparison for an empty socket is insufficient
evidence for a part. Select by physical population, and require verified
device support for populated sockets.

### C352 on both Namco systems

**A, N 21–23,124–127,751–782 and S 200–206,1173–1218.** The sound
processor programs 32 PCM voices. Each block of eight 16-bit registers
covers front/rear levels, step, flags, bank, start, end and loop. Word
index `200` is global control and `202` applies pending key changes.
Wave data can be linear 8-bit or µ-law. Test loop direction, interpolation,
phase inversion and gain ramping with isolated impulses. Keep all four
outputs in the chip. Both comparisons route the first pair to stereo.

The System 11 survey reports 16.93426 MHz at C76 and 20.0132 MHz at
C352. System 12 reports 16.737 MHz at H8 and 29.168 MHz at C352. Both
configurations instead use 16.9344 MHz and 25.4016 MHz. A's stream
uses divisor 288 (88,200 updates/s), while its description gives 576
(44,100 pairs/s). Preserve the configured update rate for comparison.
Neither the pin rate nor the DAC latch rate is settled (U-5993).

## 4. Namco System 12

**S 28–78,98–119,130–145,182–226,850–895,1118–1223.** Track
three separate choices. COH-700 is the Sony CPU PCB (CXD8661R and
CXD8654Q), COH-716 a larger-memory revision (CXD8606BQ and CXD8561CQ).
Two 1M × 16 parts give 4 MiB on the former, two 4M × 16 give 16 MiB
on the latter. The base, B and C motherboards vary in logic and program
flash population. A ROM board carries a particular banking arrangement
and often a KC-series KEYCUS or additional logic. For example, Tekken 3
uses M8F2F with KC006, while a Soul Calibur configuration uses M5F2
with KC020. COH-700 alone tells us neither device nor ROM layout.

| PSX address | Function (S 1228–1364,1506–1597,1652–1662,1717–1741,1841–1848) |
|---|---|
| `1F000000` W16 | Select the 2 MiB data page. Some decoders latch upper and lower portions separately. |
| `1F080000–1F083FFF` | 16 KiB shared RAM view into H8 space, check halfword byte order. |
| `1F140000–1F140FFF` | AT28C16 on even bytes. |
| `1F700000–1F70FFFF` W16 | Source setup for DMA5. The even byte offset supplies the low address, the written halfword the high address. |
| `1FA00000–1FBFFFFF` R | Selected data page. Optional logic can overlay registers at `1FB00000` and `1FB80000`. |
| `1F780000` onward | Mutually exclusive gun or link board overlays. CD-XA variants add another expansion decoder and IRQ10. |
| `1FC00000` | Reset program, 4 MiB region in S 3128–3148,3358–3381. Data regions there span 28 and 56 MiB respectively. |

**S 1232–1359,1520–1558,1838–1865.** The ordinary comparison starts
with page and DMA offset zero. Program selection during DMA can depend
on source bit 31 or expansion base `1F300000`. Other transfers use data
ROM. On split selectors, a coarse write followed by a fine three-bit
selection also affects the DMA source. Keep PIO and DMA latches distinct.
The comparison truncates some overruns. Its special reset preload of
twelve bytes, and a patched DMA wait on a gun variant, supply no evidence
for the actual bus master, grant or completion edge (S 1132–1139,
1250–1259,1652–1655, U-6010, U-6011).

**S 1168–1218,1275–1283,1367–1455.** The big-endian H8/3002 sees
its program at `000000–07FFFF`, SRAM at `080000–08FFFF`, C352 at
`280000–287FFF` and direct cabinet inputs at `300000–300003`.
Only part of that SRAM is exposed on the main side. VBlank drives
interrupt input 1, an ADC trigger and port B bit 7 in the comparison.
SCI0 reaches the JVS interface, with an external 14.7456 MHz divided
by eight clock source. SCI1 serves settings and an Epson R4543 RTC
with a 32,768 Hz reference. Preserve separate select, sense and shift
state. Check same-word collisions on the two buses (U-6012).

**S 182–193,898–935,1656–1662,1717–1741,2086–2159.** Distinguish
JAMMA from the JVS adapter. The connector shape does not imply USB
input. Test both 15 and 31 kHz monitor options where present. Kart Duel
assigns brake, throttle and wheel to ADC0–2 and has additional link RAM
and a second 14.7456 MHz H8. One gun kit reads the System 11 pattern
at `1F780000` and writes `1F788000`. Test trigger, offscreen and
calibration against the beam (U-6013). A console GunCon serial exchange
would require separate evidence on that kit.

## 5. Sony ZN and licensee boards

### Motherboard

**Z 75–178,189–248,270–289,304–352,419–469,2933–2972,3376–3394.**
ZN-1 uses CXD8530CQ and CXD8561Q in the comparison. The second SGRAM
position distinguishes the Capcom 1002C from 1000C. ZN-2 adds the faster
CPU/GPU pair, with a separate 67.73 MHz source still shown. The base
model has a vendor boot ROM, parallel AT28C16, SPU, cabinet registers
and a serial interface shared by the input MCU and protection devices.

| Address | Behaviour |
|---|---|
| `1FA00000`, `1FA00100`, `1FA00200`, `1FA00300` | P1, P2, service and system respectively. Active low, directions up/down/left/right on D0–3, starts on system D0–3 and coins on D4–7. |
| `1FA10000`, `1FA10100` | Extra player or harness inputs. |
| `1FA10200` R8 | D1–0 encode main RAM (0/1 for 4, 2 for 8, 3 for 16 MiB), D2 distinguishes 512 KiB from larger sound RAM, D3 reports two video banks, D7–5 revision. Encodings alone do not prove fitted parts. |
| `1FA10300` RW8 | Latched serial routing. D2/D3 select motherboard and daughtercard CAT702 lines, D4/D5 request analog and trackball reports. Recheck MCU select polarity and D7 (U-6000). |
| `1FA20000` RW8 | Coin outputs. D0/D4 meters, low D1/D5 lock the corresponding chutes. |
| `1FAF0000–1FAF07FF` | 2048 consecutive EEPROM bytes. Compare the Namco even-byte wiring. |
| `1FA51C00–1FA51DFF`, `1FA60000` | ZN-2-specific reads in Z 180–187,250–260. A toggling result in the comparison is a workaround (U-6001). |

**Z 129–149,278–288,350–352,3376–3384 and I.** SIO0 supplies clock and data.
Model the two selected CAT702 interfaces independently of operator
storage. The µPD78081 input controller has a reported 5 MHz source.
The Capcom ZN-1 inventory marks its 8 KiB firmware as undumped.
The report format in I describes external behaviour only. The comparison
shifts least significant bit first, with one DIP byte,
eight analog bytes or six packed motion bytes after the header.
It proposes a 50 µs delay and 5 µs DSR pulse. Test deselection
between bits and concurrent digital reads. Keep device inputs private,
validate their identity and exercise normal firmware-led success and
failure. There is no generic cabinet authentication response.

### Capcom ZN-1 and ZN-2

**Z 342,356–405,461,475–521,566–684,3127–3151,5984–6001,6070–6088 and Q.**
The Capcom motherboard boots from 512 KiB at `1FC00000` (Z 342,461).
The daughterboard adds a Z80, DL-1425 (QSound with a WE DSP16A),
sample ROM and regional program. Keep the motherboard SPU active on
both generations. Gallop Racer on this layout has empty sound sockets.

| PSX address | Capcom overlay |
|---|---|
| `1F000000–1F3FFFFF` R | First 4 MiB of game data, fixed. |
| `1F400000–1F7FFFFF` R | 4 MiB page, starting after the fixed portion. |
| `1FB00000` W8 | Low nibble selects page, reset zero. Check actual socket population before assuming every page exists. |
| `1FB40010/20` R | Extra buttons 4–6 on D0–2, active low. Also check extra-player port wiring. |
| `1FB60000` W8 | Command latch. Pending data asserts Z80 NMI, acknowledged by a read from I/O port zero. |
| `1FB80000–1FBFFFFF` R | 512 KiB country program, separate from the vendor BIOS. |

**Z 590–663, Q 10–57,147–175.** The 8 MHz Z80 fetches fixed code at
`0000–7FFF`, then a 16 KiB page at `8000–BFFF`. Page zero begins at
image offset `8000`. `D003` selects it with the low nibble. Private RAM
is `F000–FFFF`. The independent held INT at 250 Hz comes from a CPS-2
comparison, so measure it on ZN (U-6002). The NMI latch has its own
pending state. Do not equate an empty latch with a ready DSP.

**Q and [CPS-2 sound](../cps2/README.md).** `D000/D001` stage high
and low data. `D002` submits an address and raises DSP interrupt.
`D007` returns ready in D7. Follow the input strobe, delayed sample bus
and serial output of the running DSP. The nominal pair cadence from
60 MHz divided by 2 and 1248 is about 24.038 kHz. A port write cannot
directly produce a pair. Compare the two DAC paths separately before
mixing. Existing U-5660 and U-5661 cover common QSound pin questions.

### Taito FX-1A and FX-1B

**Z 743–855,862–905,924–1055,6003–6027.** Qualify by sound PCB.
Both select an 8 MiB region at `1F000000` with D1–0 of `1FB40000`.
D5 on the same write feeds the MB3773 watchdog. Preserve both effects
even when the page stays unchanged.

- **SROM PCB-A (FX-1A)**, e.g. Psychic Force, uses one video bank.
  The PSX side writes TC0140SYT port select at `1FB80000` and transfers
  nibbles at `1FB80002`. The Z80 accesses `E200/E201`. Pairs of
  nibbles have independent full indications and gated NMI. The interface
  also drives reset (Y). The 4 MHz Z80 has fixed ROM below `4000`, a
  16 KiB page at `4000` (reset page one, `F200` D2–0), RAM at
  `C000–DFFF` and an 8 MHz Yamaha at `E000–E003` driving INT. Z's
  board notes say YM2610, the configuration selects YM2610B (U-6003).
- **ZROM PCB (FX-1B)**, e.g. RayStorm (one bank) or G-Darius (two),
  adds 512 bytes of FM1208S FRAM on even bytes at `1FB00000–1FB003FF`.
  `1FB80000/02` write indirect data/address, `1FBA0000` triggers the
  sound processor, `1FBC0000` reads a possible busy indication and
  `1FBE0000–1FBE01FF` exposes 256 shared bytes on even lanes.
  Constant ready in the comparison needs testing (U-6004).

**T, L.** Zoom uses a Panasonic MN1020012A at 12.5 MHz. It sees program
at `080000–0FFFFF`, work RAM at `400000–41FFFF`, ZSG-2 at
`800000–8007FF`, TMS57002 data at `C00000` and the mailbox at
`E00000–E000FF`. The 25 MHz ZSG-2 has 48 channels, key-on masks at
byte offsets `600–604` and key-off at `608–60C`. Four buses carry two
effect sends and direct stereo to the 12.5 MHz TMS57002. The comparison
sample rate is 25 MHz / 768, about 32.55 kHz. Check DSP upload, empty
interrupt, coefficient changes and final stereo gain. A later ZFX-2
marking needs separate qualification. The 68000 appears on other ZN
boards below.

### Other ZN-1 overlays

These configurations use two video banks and 8 MiB game windows.
Do not infer the daughterboard solely from the BIOS vendor (Z 6125–6128).

| Population | Bank and sound interface | Evidence |
|---|---|---|
| Tecmo TPS, e.g. Dead or Alive ++ | Byte selector `1FB00006`, reset page zero, nine entries in the comparison. Base audio uses the SPU. Cool Boarders Arcade Jam adds opposing FIFOs at `1FB00000`, status `1FB00003`, 4 MHz Z80 ports `90/91` and 16.9344 MHz YMZ280B at `84/85`. A link Z80 is a separate option. | Z 2776–2912,6104–6110 |
| Eighting/Raizing, e.g. Bloody Roar | Low two bits of the serial select also bank ROM. Byte command `1FB00000`, IRQ2 strobe `1FB00004`. A 12 MHz 68000 reads `180009` and drives a 16.9344 MHz YMF271 at `100000–10001F`. | Z 1527–1587,6053–6063 |
| Atlus, Heaven's Gate | Page bits D1–0 at `1FB00002`. A 16-bit write at `1FB00000` asserts IRQ3 on a 10 MHz 68000. Read at `100000`, YMZ280B at `200000–200003` with separate IRQ2 and 16.9344 MHz input. | Z 2450–2506,6043–6044 |

## 6. Konami GV (Baby Phoenix)

**V 43–153,585–627,1312–1336.** ZV610 has CXD8530BQ, CXD8514Q
and CXD2922BQ. GV999 changes these to CXD8530CQ, CXD8561Q and
CXD2925Q and provides CN4 for extra boards. Both use a common 512 KiB
BIOS. A Mode 1 data track and CD-DA tracks are reported. The drive
has a physical analog audio connection via CN8. Keep the drive output
and SPU output separate before the cabinet mix. The model uses the
earlier Sony pair, so record the actual PCB for video tests.

| Address | GV behaviour (V 410–459,585–692,697–756 and F) |
|---|---|
| `1F000000–1F00001F` | NCR53CF96 on even bytes. Relative byte offsets `00/02` count, `04` FIFO, `06` command, `08` status/destination, `0A` interrupt/timeout, `0C` sequence/sync period, `0E` FIFO flags/sync offset. |
| `1F100000/04/08` | P1, P2, P3/P4. P1 D9–12 are start, coin, service, test active low. D13 is EEPROM data out, positive sense. |
| `1F180000` W | 93C46 data in, select, serial clock on D0, D1, D2 respectively. |
| `1F680000–1F68000F` | Two MB89371 serial channels, low byte per halfword, 4 MHz comparison input. |
| `1F380000` and `1F680080` onward | Daughterboard-specific. Dead Eye adds flash and two pairs of gun coordinates. Simpsons Bowling uses four 29F016A parts behind an address/data port and a µPD4701 counter with a separate reset read. |

**V 43–52,463–517,585–605 and F.** Start with a 16 MHz initiator (32 MHz
divided by two), ID 7, and Toshiba XM-5401 target ID 4. V reports an
XM-5401B in one cabinet. Record the drive revision for timing tests. Selection,
command, data, status, message and bus release remain visible. Pack four
successive FIFO bytes into a little-endian DMA5 word and preserve a
partial word across DRQ withdrawal. Test both directions. Reading the
controller interrupt register consumes the cause, separately from
acknowledging IRQ10 at the PSX. The comparison drains immediately while
requested. Actual service spacing is open (U-6020).

**V 149–153,594,632–646,689–692,1312–1458.** The EEPROM is 64 × 16,
with 128-byte big-endian factory images. Test serial word order before
import. The survey reports a startup error after swapping the disc alone
or supplying a blank part. Treat the matching factory image as a verified
input, then retain writes separately. Never silently reseed an operator's
existing save to make a disc pass (U-6021).

## 7. Konami System 573

### Motherboard and startup

**K 45–93,113–135,765–791,2187–2256,2262–2319 and D 215–241,2534–2608,3713–3720.**
The board combines CXD8530CQ, CXD8561Q/BQ and CXD2925Q with an
H8/3644 JVS controller, cabinet ASICs and a 512 KiB boot device.
The kernel sets DEV0 and services the watchdog during startup. The
shell tests ROM, main and video RAM, sound memory and the JVS controller.
700A01 can test the first video bank twice. 700B01 selects the second
bank correctly. Record the revision and the tested addresses.

With DIP 4 on, the shell tries slot 2, slot 1 and internal flash in
that order before falling back to disc. With DIP 4 off it takes the
disc route. Flash has an executable at byte offset `24` with a preceding
checksum. The IDE primary master supplies a root `PSX.EXE` on disc.
A successful flash boot can occur without a drive. Let the firmware
perform selection, POST, validation and error resets. An installer may
subsequently change the writable devices and request a different disc.

| Address | Behaviour (K 113–183,223–324,506–541,633–726,765–791, D 965–1035,1140–1149, H) |
|---|---|
| `1F000000–1F3FFFFF` | 4 MiB window. Bank 0–3 selects one of four pairs of 2M × 8-bit flash chips, 4–15 unused, 16–31 slot 1 and 32–47 slot 2 (decimal). |
| `1F400000` W16 | D0–2 ADC0834 serial pins, D3–4 meter coils, D5 amplifier, D6 external and D7 SPU enables, D8 releases JVS MCU reset. |
| `1F400004/06/08/0A/0C/0E` | DIP/cassette/JVS status, miscellaneous inputs, main JAMMA, JVS receive, two extension words. Main low byte P2, high P1, active low, left/right/up/down then three buttons and start. |
| `1F480000–1F48000F`, `1F4C0000–1F4C000F` | IDE command and control banks, stride two bytes. |
| `1F500000`, `1F520000`, `1F560000` | Bank D5–0 plus cartridge line direction D6, JVS received-word acknowledge, IDE reset respectively. |
| `1F5C0000`, `1F600000` | Watchdog clear and cabinet outputs. K reports roughly 350–400 ms to expiry then about 50 ms reset, jumper dependent. |
| `1F620000–1F623FFF` | M48T58, low byte of each halfword. 8184 battery bytes plus eight clock/control bytes at `1F623FF0` onward. D6 freezes BCD read buffers, D7 falling commits staged clock writes. |
| `1F640000–1F6400FF` | Optional I/O PCB window. Decode by population and FPGA configuration. |
| `1F680000`, `1F6A0000` | JVS transmit and cassette output latch. |

**K 59–70,115–125,324–352,440–504,633–655 and D 241–243,391,1151–1203.**
The drive survey includes CR-583 and CR-587 units. Qualify each separately.
Use 16/32-bit writes after DEV0 setup. Byte writes need measurement
(U-6030). The cards expose linear memory on a 16-bit bus without card
DMA or PC Card I/O space. The ATAPI data port is 16 bits. Poll busy
and DRQ at `1F48000E`. This read releases the drive interrupt.
`1F4C000C` gives the same status without doing so. Acknowledge the
PSX IRQ10 latch independently. **DMA5 is manual**. The drive observes
PIO cycles, with two data halfwords per PSX word. Do not invent a
DMARQ handshake from GV's FIFO model. D uses a timer and even extends
some reads. Probe actual data-phase boundaries (U-6031). Drive audio
uses an external connection. No retail controller XA path is implied.

**K 728–791,1368–1428,1444–1456, D 2560–2579,2644–2723 and E.**
JVS uses 115200 bit/s RS-485. The MCU buffers little-endian pairs,
uses a ready handshake on transmit and requires a separate acknowledge
after each received word. Test odd packet length and absent responders.
SIO0 is normally unused even where a JVS accessory accepts console cards.
The security cassette has its own latches, handshaking and optional
identity device. Distinguish install and game cassettes, X76F041,
X76F100 and ZS01, and separate DS2401s on cassettes and I/O boards.
K questions production use of X76F100 while E and D describe it for
some configurations. A declared image length includes device metadata
and cannot alone establish silicon type (U-6032).

### Panel and audio populations

**D 95–114,2073–2140,2727–2731,2793–2802,3032–3046,3066–3072,
4264–4275,5715–5737,6281–6292,6444–6456,6531,6551.** Hyper Bishi
Bashi Champ has a flash-only configuration with a timekeeper seed.
Salary Man Champ uses a disc, cassette with ID and serial lamps.
Original Dance Dance Revolution (BEMANI) uses the analog I/O path. The 5th Mix
comparison adds a digital board, slot 2 card, ZS01 cassette and JVS
reader. These are separate integration fixtures. A three-button panel,
music game or publisher name cannot determine the expansion type.

**K 814–898,1197–1256,3768–3779,3814–3840, H and J.** The analog
GX700 board exposes light banks at offsets `80/88/90/98`. Digital
GX894 has 28 open-drain outputs, 128 KiB SRAM and three 8 MiB DRAM
areas in order 22H, 22J, 22G. J uses a 32 MiB address space. The last
8 MiB are unaccounted for physically (U-6033). The XC9536 CPLD answers
in `F0–FF` before the XCS40XL FPGA is configured. DAC reset is at
`F4`, configuration control/status at `F6`, upload at `F8`. Test
partial uploads and reset before granting access to the FPGA or its
one-wire ID at `EE`. A custom homebrew bitstream proves only its own
functions. The 29.45 MHz oscillator supplies the programmable logic
and a divided 14.725 MHz MAS3507D input. A second 19.6608 MHz source
is present. D 2620 uses it for the board device, which does not
establish the MPEG clock.

| Digital offset | Operational contract (K 975–1098,1138–1188, J 82–129,308–342, R) |
|---|---|
| `A0/A2`, `A4/A6` | High/low halves of stream start and end. Keep these apart from host DRAM cursors. |
| `A8` R, `AA` R/W | MPEG frame count, then status with request/error/frame-sync/clock-ready on D12–15. Writes to `AA` drive reset and PIO select. |
| `AC`, `AE` | MAS I²C and feeder control. D13 and D14 together permit feeding. D12 mirrors play selection even when disabled. D15 gates the counter on frame-sync rises and clearing it resets the count. |
| `B0/B2`, `B4`, `B6/B8` | Write pointer, word data, read pointer. The comparison advances the corresponding byte pointer by two. Reads of possible mirrors need not advance or prefetch. |
| `CA/CC/CE` | DAC count high, low and delta on applicable revisions. Distinct from MPEG frames. |
| `E0/E2/E4/E6`, `FA/FC/FE` | Light banks split between programmed and always-available logic. |

**K 983–1055,1092–1096,3814–3834 and R.** Follow compressed-data
demand, frame sync, decoder buffering and I²S delivery through the DAC.
R estimates a counter with a 44.1 kHz time base and different start
conditions for Solo. Establish which edges advance it during pause,
underrun and restart (U-6034). Compare input-to-light and input-to-DAC
latency, separately from the mixed host stream. Protected streams require
a supported device and authorized inputs. No protection material or
replacement responses belong in test vectors.

## Behaviour and quirks across boards

These are suggested discriminating tests for the comparisons above.

1. **Bank write without readback.** On System 11, write the ROM8(64)
   upper selector and read the overlapped ROM before writing a page.
   On FX-1, repeat an unchanged page with a watchdog transition. A
   read-only ROM mapping misses both effects (N 540–558,650–661, Z 862–905).
2. **The same EEPROM needs different lane tests.** Write adjacent
   logical bytes using consecutive addresses on ZN and even addresses
   on Namco. Check the neighbouring bytes after programming completes
   (Z 176, N 627, S 1268–1283).
3. **Three meanings of DMA5.** Hold the channel configuration constant
   and vary the producer. Observe selected ROM words, individual SCSI
   requests or paired IDE reads. Count the last RAM write separately
   from interrupt release (S 1303–1364, V 463–517, K 470–504).
4. **POST can miss a bank.** Start 573 with opposite markers in the
   two VRAM banks. Compare which rows each BIOS actually touches
   (K 2283–2286). A successful memory test alone cannot establish
   high-page rendering.
5. **Command acceptance and audible output are separate.** On ZN,
   distinguish latch consumption, DSP ready and serial output. On
   GX894 compare frame sync and DAC count during starvation (Z 590–663,
   Q 147–175, K 975–1098, R 81–131).

## 8. Known unknowns

The following records cover board deltas. Existing [PSX questions](../psx/README.md#6-open-questions)
still apply where the underlying mechanism is shared.

- [U-5980](../../unknowns/U-5980-psx-arcade-clocks.md) — CXD8661R clocks.
- [U-5981](../../unknowns/U-5981-psx-arcade-gpu-v1.md) — CXD8538Q commands.
- [U-5982](../../unknowns/U-5982-psx-arcade-video-bank.md) — Arcade GPU high rows.
- [U-5990](../../unknowns/U-5990-psx-arcade-gp11-sound.md) — System 11 Sony audio.
- [U-5991](../../unknowns/U-5991-psx-arcade-rom8.md) — ROM8 and ROM8(64).
- [U-5992](../../unknowns/U-5992-psx-arcade-c76-mailbox.md) — C76 interrupt and shared SRAM.
- [U-5993](../../unknowns/U-5993-psx-arcade-c352-rate.md) — Namco C352 clock and DAC.
- [U-6000](../../unknowns/U-6000-psx-arcade-zn-serial.md) — ZN SIO0 routing.
- [U-6001](../../unknowns/U-6001-psx-arcade-zn2-status.md) — ZN-2 audio status.
- [U-6002](../../unknowns/U-6002-psx-arcade-zn-latch.md) — Capcom ZN sound interrupt.
- [U-6003](../../unknowns/U-6003-psx-arcade-fx-opnb.md) — Taito SROM Yamaha variant.
- [U-6004](../../unknowns/U-6004-psx-arcade-zoom-busy.md) — FX-1B Zoom handshake.
- [U-6005](../../unknowns/U-6005-psx-arcade-zn-capcom-holes.md) — Capcom ZN empty sockets and holes.
- [U-6006](../../unknowns/U-6006-psx-arcade-zn-open-port-bits.md) — ZN cabinet port bits with no known source.
- [U-6010](../../unknowns/U-6010-psx-arcade-s12-reset.md) — System 12 reset ordering.
- [U-6011](../../unknowns/U-6011-psx-arcade-s12-dma.md) — System 12 DMA5 source and tail.
- [U-6012](../../unknowns/U-6012-psx-arcade-s12-shared.md) — System 12 shared RAM.
- [U-6013](../../unknowns/U-6013-psx-arcade-gun-latch.md) — Namco gun interface.
- [U-6020](../../unknowns/U-6020-psx-arcade-gv-drq.md) — GV SCSI DMA5.
- [U-6021](../../unknowns/U-6021-psx-arcade-gv-eeprom.md) — GV factory EEPROM.
- [U-6030](../../unknowns/U-6030-psx-arcade-dev0.md) — System 573 expansion lanes.
- [U-6031](../../unknowns/U-6031-psx-arcade-ide.md) — System 573 IDE timing.
- [U-6032](../../unknowns/U-6032-psx-arcade-cassette.md) — System 573 cassette population.
- [U-6033](../../unknowns/U-6033-psx-arcade-digital-ram.md) — GX894 DRAM decode.
- [U-6034](../../unknowns/U-6034-psx-arcade-digital-sync.md) — GX894 playback counters.

## 9. References

**P** — [TopEmu PlayStation survey and references](../psx/README.md#references),
especially §§1.1–1.6 and 1.8–1.11, and
[ADR-0053 §§2,4](../../adr/0053-playstation-family.md). Use the
[retail reference policy](../../process/CLEAN-ROOM.md#existing-emulators-are-the-baseline-owner-2026-12-09)
for common chips. Follow PSX-SPX where documented, then Mednafen
with native software rendering. The arcade comparisons below propose
no policy change.

**G, K** — PSX-SPX contributors, [revision 6d7d1bc](https://github.com/psx-spx/psx-spx.github.io/tree/6d7d1bc106a7e0b616b0330fe58401ab1ba57f0f/docs).
**G** `graphicsprocessingunitgpu.md:120–130,372–400,442–448,682,801–820,917–957`
([GPU versions](https://psx-spx.consoledev.net/graphicsprocessingunitgpu/#gpu-versions)).
**K** `konamisystem573.md:45–135,143–541,573–607,633–791,814–923,975–1285,1368–1456,2187–2319,3768–3840,3878–3890`
([System 573](https://psx-spx.consoledev.net/konamisystem573/), spicyjpeg,
Naoki Saito, 987123879113 and collaborators). K credits MAME work.
**H** — spicyjpeg, [573in1 at b57da08](https://github.com/spicyjpeg/573in1/tree/b57da08e27f1b2b16a949720a57c05afd19be2b5),
`doc/fpga.md:4–30,42–103`, `src/ps1/registers573.h:52–76,108–122,150–180`,
`src/common/rom.hpp:28–31`. K and H overlap in authorship.

All entries below are by MAME contributors at
[7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src).
Paths start under `src/`. Ranges include evidence for comparison choices
and their limitations. Hardware and driver notes within a file can disagree.

| Ref | File and lines | Evidence |
|---|---|---|
| C | `devices/cpu/psx/psx.cpp:1354–1449,1758–1800,3364–3365,3478–3482`, `devices/cpu/psx/psx.h:182–183` | Memory windows, clock accounting and serial inputs |
| M | `devices/video/psx.cpp:28–69,459–481,3116–3134,3166–3190,3265–3299,3385–3402` | Revision, row lookup and transfers |
| N | `mame/namco/namcos11.cpp:13–89,94–166,206–258,404–422,540–685,703–889,891–1002,1674–1694,2054–2070` | PCB variants, input, banking, program and sound |
| B | `mame/namco/namcomcu.cpp:4–23,50–53,76–78,101–104` | C76 identity and internal firmware size |
| A | `devices/sound/c352.cpp:12–16,58–170,175–251,338–353`, `devices/sound/c352.h:24–32` | PCM register units, mixing and rate discrepancy |
| S | `mame/namco/namcos12.cpp:28–119,130–226,850–935,1118–1455,1506–1597,1652–1662,1717–1749,1838–1865,2086–2159,3128–3148,3358–3381,3678–3681` | CPU and ROM boards, MCU, DMA and kits |
| P2 | `mame/namco/namcops2.cpp:7–24` | PS2 boundary |
| Z | `mame/sony/zn.cpp:75–289,304–405,419–521,566–684,743–855,862–1055,1527–1587,2450–2506,2776–2912,2933–2972,3127–3151,3376–3394,5984–6027,6043–6063,6070–6088,6104–6128` | Motherboard, vendor overlays and example populations |
| I | `mame/sony/znmcu.cpp:23–140` | Input reports and line timing |
| Q | `devices/sound/qsound.cpp:10–57,147–175,247–253,278–395` | DSP pins and pair period |
| Y | `mame/shared/taitosnd.cpp:11–34,88–110,118–208` | TC0140SYT |
| T | `mame/sony/taito_zm.cpp:5–26,59–79,84–129,139–176,189–209` | Zoom clocks, interface and routing |
| L | `devices/sound/zsg2.cpp:14–46,120–148` | Voice and key registers, stream clock |
| V | `mame/konami/konamigv.cpp:5–153,410–517,585–692,697–756,1312–1458,1469–1476` | GV survey, SCSI, panel and seed |
| F | `devices/machine/ncr53c90.cpp:29–41,84–134,213–218,1087–1127` | Initiator ports and interrupt release |
| D | `mame/konami/ksys573.cpp:31–41,95–114,143–243,391,965–1035,1140–1218,2073–2140,2534–2802,3032–3072,3713–3720,4264–4275,5715–5737,6281–6292,6444–6456,6531,6551` | Installation, device populations and comparison timing |
| E | `mame/konami/k573cass.cpp:65–127,171–195,253–294` | Cassette devices and IDs |
| J | `mame/konami/k573dio.cpp:33–73,82–150,177–180,308–342` | Expansion hardware and RAM ports |
| R | `mame/konami/k573fpga.cpp:23–25,56–143,192–230,294–356` | Demand, frame sync and counter comparison |
