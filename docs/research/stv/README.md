<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega ST-V hardware study

Sega Titan Video is a Saturn-derived arcade motherboard. Two SH-2s,
the SCU, two video processors, sound subsystem and SMPC survive the move
to a cabinet. The most important change for software is **who answers
each access**. Game ROM occupies both cartridge selects. The normal
board leaves the CD select vacant. Test and coin switches reach a
separate I/O controller on the CPU bus. SMPC port pins select the game,
clock the settings memory and control sound. [S pp. 2–8,21, M 1063–1285,
D 321–336, I 486–526]

[Implementation plan](plan.md) · [Saturn baseline](../saturn/README.md) ·
[Arcade contract](../../adr/0075-arcade-family.md) · 2026-12-29.
No hardware run, compatibility claim, media or key material.

## Evidence and scope

[References](#references) use printed pages and pinned source lines.
**Official** applies to S and to the cited Saturn manuals on their own
chips. Applying a console rule to ST-V is a **model** choice unless
confirmed separately. MAME (M and related files) and Mednafen (D and
related files) are each **single-source**. **Consensus** below is limited
to independently matching behaviour. Agreement between inventories is
corroboration, since their provenance may overlap. **Unknown** links to
a measurement question. No observation here is labelled hw-measured.

Start with a standard JAMMA cabinet and one cold-installed cartridge.
S pp. 2,6 shows the main connector and requires board 839-0724 at CN5
on the illustrated assembly. S pp. 8,12–13,18 also describes four
positions and an operator choice of Alone or Multi. Physical population,
menu policy and compatibility with the selector are separate properties.
The manual's factory diagnostics include SIMM and SCSI tests (p. 21).
Their presence in firmware does not establish fitted development hardware.

## 1. Silicon and clocks

**S pp. 1–3,21, T §§1–7, M 1183–1285, MS 190–201,466–481,
MH 442–443, D 1404–1428,1510–1518.** Use the Saturn chip contracts
for both processors, their caches and DMACs, SCU arbitrator, timers,
DSP and three DMA levels, VDP1 drawing and erase, VDP2 raster and
composition, SCSP slots and effects, 68EC000 and SMPC command engine.
The evidence supports compatible functions. It does not identify every
package suffix or revision. In particular T §1 lists 315-5687 for the
Yamaha SCSP. The YMF292-F designation alone cannot identify the fitted
part or its memory population.

| Consumer | Nominal operating point | Evidence and ST-V qualification |
|---|---|---|
| Master and slave Hitachi SH7604 (SH-2), SCU system cycles, VDP time base | 320 mode at 26.8741 MHz or 352 at 28.6364 MHz | T SMPC p. 3, official. Power up narrow. M uses a doubled video reference, each SH at half of it. MS switches both together. |
| SCU DSP | One instruction slot per two system clocks, about 13.437 or 14.318 MHz | T SCU pp. 2,77–79. Keep transfer stalls separate. |
| VDP2 output | System / 4 for 320,352 dots or / 2 for 640,704 | T §4 and [raster timing](../saturn/timing.md). High resolution doubles active pixels per timing dot. |
| Yamaha SCSP and sound CPU | 22.5792 MHz, 512 clocks per stereo sample (44.1 kHz), 11.2896 MHz for 68EC000 | T SCSP pp. 2–4,11. M 1201,1273–1280 agrees on rates but questions the divider. |
| SMPC and RTC | 4 MHz and 32.768 kHz | T SMPC pp. 2–3 and PAL pp. 11,21,43. M 1218 and S p. 11 support a separate manager and calendar. |
| CD controller | Absent on base board | M 1112–1116,1321–1331,3120–3157. A fishing cabinet adds a 20 MHz crystal and SH-1 board (§7). |

**Model and disagreement.** Both references give ST-V non-PAL timing
even with European firmware. Use the Saturn NTSC nominal frequencies
3843/143 and 315/11 MHz (1708 and 1820 clocks per line). M instead
scales 14,318,181 Hz by 3.75 or 4 before halving for the CPUs, about
26.8466 or 28.6364 MHz. The Saturn manuals themselves disagree on 320
(T §3, U-4800). Preserve the common line period in the model and measure
the actual ST-V divider and revision straps (U-6040). The rounded
integer grid in [the plan](plan.md) is a simulation choice.

## 2. SH-2 memory map and Saturn delta

Addresses below are hexadecimal, physical, inclusive, big-endian.
The cache-through alias adds 20000000. Decode the processor's internal
spaces first. The CPU bus reaches high RAM over 32 lines and the SCU
bridges to 16-bit A and B buses. Entries describe useful ranges, with
mirror hypotheses separately. **T §§1–2** (SCU pp. 4,6–7, PAL pp. 11–14,
38–40, H pp. 135–136,151,216), **M 444–462,1063–1128, MS 205–233,
D 202–336, DS 351–372**.

| Physical range | Retail Saturn | ST-V contract or difference |
|---|---|---|
| 00000000–0007FFFF | 512 KiB IPL | 512 KiB ST-V boot ROM at IC8, both CPUs. Separate firmware family. |
| 00100000–0010007F | SMPC, odd bytes | Same offsets. Direct pin loads change (§4). |
| 00180000–0018FFFF | 32 KiB backup RAM on odd bytes | Both references decode it separately from EEPROM. No assumption of console formatting or battery life. |
| 00200000–002FFFFF | 1 MiB low work DRAM | Same. Upper MiB disputed. |
| 00400000–0040001F | Unmapped | 315-5649 I/O on odd bytes. Outside A-bus DMA range. See §5. |
| 01000000–017FFFFF, 01800000–01FFFFFF | MINIT, SINIT decode windows | Word writes pulse the other CPU's FRT capture, slave then master respectively. Use base addresses for software (T DUAL pp. 1,4–5). |
| 02000000–03FFFFFF | A CS0, 32 MiB | Selected cart offsets 0000000–1FFFFFF. |
| 04000000–04FFFFFF | A CS1, 16 MiB including retail ID | Cart offsets 2000000–2FFFFFF, with fitted overlays. No automatic console ID at 04FFFFFF. |
| 05000000–057FFFFF | A dummy | No standard game ROM or JAMMA registers. Link use remains a lead (M 28, U-6063). |
| 05800000–058FFFFF | A CS2, CD block | No base responder, drive interrupt, sector clock or CD audio. See §7. |
| 05A00000–05A7FFFF | 512 KiB SCSP RAM | Start with 512 KiB. Expansion half disputed below. |
| 05B00000–05B00EE3 | SCSP registers, gaps | Same register offsets, M decodes a 4 KiB page. |
| 05C00000–05C7FFFF | 512 KiB VDP1 VRAM | Same command, texture and table memory. |
| 05C80000–05CBFFFF | 256 KiB VDP1 drawing surface | Same single aperture onto two 256 KiB buffers. Display ownership changes on exchange. |
| 05D00000–05D00017 | VDP1 control and status | Same, M decodes through 1F. |
| 05E00000–05E7FFFF | 512 KiB VDP2 VRAM | Same, M repeats into the next 512 KiB. |
| 05F00000–05F00FFF | 4 KiB colour RAM | Same CRAM modes. M's decode through 05F7FFFF does not increase capacity. |
| 05F80000–05F8011F | VDP2 registers | Same, M maps a wider window through 05FBFFFF. |
| 05FE0000–05FE00CF | SCU registers, gaps | Same DMA, DSP, timer, IRQ and bus controls. |
| 06000000–060FFFFF | 1 MiB high work SDRAM | Same, mirrored to 07FFFFFF in M and T's model. |

**U-6041.** M mirrors low RAM at 00300000. D 202–241 leaves a hole
there and repeats the boot ROM at 00080000. M maps only the first
512 KiB of boot. D repeats backup through 001FFFFF with FF on even
bytes, MS returns zero on those lanes. Begin with D for these aliases.
Neither a region's erased fill nor an inactive device defines bus decay.

**U-6042.** M 37–38,1075,1119–1128 and MS 205–216 expose a full MiB
and note expansion accesses by Stress Busters. D's sound model
(DA 423–451, DS 351–372) returns zero and discards writes in the upper
half. Use D provisionally at 05A80000–05AFFFFF and sound CPU
080000–0FFFFF. Address 100000 on the sound CPU starts the SCSP page.
For aligned accesses at 200000–7FFFFF DA 423–548 also distinguishes
ST-V all-ones reads and ignored writes from a retail missing acknowledge.
Test the upper half from both sides before assuming extra RAM or a mirror.

## 3. Cartridge and SCU transactions

**M 55–79,469–482,1138–1148,1395–1447, L 6–16, C 130–223,251–256,
I 249–268.** A slot presents one sparse 48 MiB aperture. A CS1 address
continues the same image past 32 MiB. No general page register appears in
these sources. Switching slots changes the backing board for both selects.
The 8 MiB banks in §6 belong to a particular device. Preserve sockets,
lane wiring and aliases separately from logical capacity.

- The BIOS can see the header on the odd byte lane starting at offset
  1 (IC13), or as consecutive bytes starting at 00200000 (IC7).
  Compare the first 256 logical bytes through the appropriate view.
  The two views can be populated independently. In the byte-wide view
  logical byte n is at 2n+1. Empty neighbours matter for early firmware
  (M 9–10). Begin with FF for declared erased gaps.
- **Worked layouts.** Cotton 2 uses 2 MiB at 00200000 and 4 MiB
  devices from 00400000 through 01FFFFFF (M 2229–2241, B 607–621).
  Die Hard Arcade has 1 MiB on odd addresses below 00200000.
  M 2284–2296 and L 63–78 repeat that source *contiguously* at
  00200000 and 00300000. B 794–807 leaves those copies out. Use M
  for this population, test both hypotheses (U-6051). Intro Don Don
  instead has a repeated 512 KiB odd-lane ROM and a separate repeated
  1 MiB word ROM (M 2502–2516).
- For the common layout, the five successive 4 MiB positions from
  00400000 correspond to test labels IC2–6, followed by IC1 at 01800000
  and IC8–12 from 01C00000. These are diagnostic names. For example
  M 2363–2372 describes a flash population behind a different logical
  grouping, and M 3201–3205,4094–4114 describes grouped photo-board
  checks and spaced 2 MiB loads. Preserve blank fitted parts and holes.
- M 1138–1169 maps PDR1 bits 1–0 to positions 1–4 in binary order.
  Its empty position is zero-filled, unlike its usual erased sockets.
  L describes a subset marked CART-AM, including Sand-R and Virtua
  Fighter Remix (254,403). Do not promise arbitrary four-game combinations
  or hot insertion. U-6050 covers changeover and absent-slot reads.

**Bus rules.** T SCU pp. 16–18,27,41–48,57–72 and FIX items 9,11,20–25,
[bus costs](../saturn/bus-costs.md#a-bus-settings-and-refresh) and
[DMA study](../saturn/scu.md#dma-legality). Offsets from 05FE0000
are 00/20/40 for the three DMA register groups, 60 stop, 7C status,
80–8C DSP ports, 90–98 timers, A0/A4/A8 masks/status/acknowledge,
B0/B4/B8 ASR0/ASR1/AREF, C4/C8 region select/version. Keep the master
vectored by the SCU, slave blank levels 6 and 2, and sound and SMPC
requests on vectors 46 and 47. A missing CD block cannot drive external
interrupt 0.

ASR0 upper/lower half governs CS0/CS1. ASR1 covers dummy/CS2. For the
existing 16-bit estimate, charge 5 plus bits 7–4 and the read/write
extension bit (13/14). Subsequent burst halves cost 2 plus bits 11–8
when bits 3–2 enable bursting. With zero settings a long read costs ten
system clocks. Width, external waits, refresh and boundaries require
separate validation (U-6051, U-4803, U-4831). Sega withdraws preread.
The model issues both aligned halfword reads behind the SCU even on a
narrow CPU read. Retain the requested lanes as well as the actual strobes.

For levels 2 then 1 then 0, direct or indirect, cart data can go to B
or high RAM. Sega permits a fixed source only for external area 4 I/O
(T SCU pp. 41–46, FIX items 3,16–19). Treat a fixed-source transfer
from a cart overlay as a probe of actual bus behaviour (U-6052). A B
destination takes a 32-bit unit in two writes, applying its add per half.
Direct same-bus and low-RAM targets raise illegal DMA (4C), successful
levels raise 49/4A/4B. Indirect descriptors give count, destination and
source, with end in source bit 31. Invalid entries follow different
rules (T SCU study, U-4830). B/C to A is prohibited for software even
where the controller attempts the write. Keep DSP DMA distinct. Both
SH-2s, their DMACs, SCU levels and DSP must see the selected endpoint
in grant order. Cache hits need no new cart read.

## 4. Boot, area, SMPC and retention

**M 83–91,1057–1061,1218–1228,2089–2163, D 1404–1428,1495–1518,
2444–2446.** The conventional auxiliary set is `stvbios`. Choose one
512 KiB revision, normalize the dumped word byte order once and fetch
the SH-2 reset vectors from it. These are device markings and dates
(single-source M), not interchangeable firmware slots.

| Market | IC8 identification, earliest first |
|---|---|
| Japan | EPR-17740 (1995-01-31), 17740A (02-20), 17951A (04-25), 19730 (1997-02-17), 20091 (08-21), 23603 (2000-10-24) |
| USA | EPR-17741A (1995-02-20), 17952A (04-25) |
| Europe | EPR-17954A (1995-04-25) |
| Taiwan | EPR-17742A (1995-02-20), 17953A (04-25), 19854 (1997-05-15) |
| Other | Development 1.061 and debug 1.10 are separate. EPR-18343 is the fishing board's special firmware. |

M defaults to 23603 for Japan, D to 20091. Both list 17952A and
17954A. Treat a replacement multi-BIOS as an explicit image and selector
with its own identity. The inventory establishes regional alternatives,
not a stock universal ROM. Multi-cartridge mode is a separate setting.
Keep area pins, image, cart territory and raster independent. For instance
M 4365–4366 lists U/E/T for Die Hard Arcade and J for Dynamite Deka.
The Taiwan variant at M 2963–2966 requires Taiwan firmware.
T SMPC p. 40 assigns Japan 1, North America 4 and Europe C. M normally
reports 1 and explicitly sets 4 for one configuration. D selects by area.
Preserve mismatches for firmware to diagnose (U-6040).

**Direct ports.** T SMPC pp. 5–12,36–41, M 1151–1180,1218–1234,
1508–1529, I 486–526. Odd byte offsets from 00100000 are IREG 01–0D,
COMREG 1F, OREG 21–5F, SR/SF 61/63, PDR1/2 75/77, DDR1/2 79/7B,
IOSEL 7D and EXLE 7F. Respect direction (one drives) and port owner
before sampling pins. INTBACK still reports status and RTC. No console
pad packet represents the JAMMA controls.

For INTBACK, separate OREG8 cartridge code from OREG9 area, OREG10
bit 0 sound reset and OREG11 bit 6 CD reset (T SMPC pp. 36–41).
The slot number is a port output. It does not establish what OREG8
returns. Measure the reset indications on a board without a CD drive
as well as the area and slot signals (U-6040).

| Pins | Function |
|---|---|
| PDR1.0–1 | Slot select (M). M and I disagree on undriven levels, including bit 5 (U-6050). |
| PDR1.2/3/4 → memory | CS, SK, DI respectively, active-high select and rising clock (consensus). |
| PDR2.0 ← memory | DO, including programming status (consensus). |
| PDR2.4/3 | Bit 4 high holds the sound CPU. I associates bit 3 changes with SCSP reset and runs the CPU with both clear. M only implements bit 4. Follow I provisionally, keep the console SNDON path separate (U-6042). |
| PDR1.6, PDR2.6 | Trigger candidates. Test EXLE and VDP2 external latch separately from a hit on the hammer panel (U-6062). |

**Serial memory.** M 1234 identifies AK93C45F but substitutes a 93C46
in ×16 mode. I 55,348–366 and E 39–233 support 64 words, 128 bytes,
high byte first. Begin with E's leading low clock before the start one,
two opcode and six address bits, MSB first. Read (10 binary) returns a
dummy zero followed by 16 bits and continues through address wrap. Write
(01) collects 16 bits. Control (00) with address prefix 11/00 enables or
disables programming, 01 selects write-all. E starts a 10 ms busy period
at deselect after a complete write. DO polls low when reselected during
busy. This is a comparison duration, **not measured**. E records an
enable latch but does not check it on the ordinary commit path. Retain
write protection and distinguish unsupported erase operations pending
U-6060. Do not equate protocol compatibility with identical part timing.

**Operator-visible contract (official S pp. 7–20).** After power-on,
Test opens the menu. Service moves the cursor and Test selects. Holding
Test through power-up instead calls factory checks (p. 21). Check board
memory, populated carts, CRT, switches, date, system and coin assignments,
bookkeeping and each game's test. Leaving the menu via Exit registers
settings. Changing cabinet type, Alone/Multi or coin assignments clears
bookkeeping. System-only clear and all-data clear have different scope.
Let firmware perform these operations. The game selector, attract sound,
selection time, common versus individual credits and 1–4 player setting
can change whether a game starts.

I 213–245,300–334 suggests a mirrored settings record with player count
minus one in bits 1–0 of the word at byte 1A, Alone in bit 5, attract
sound in bit 6 and vertical in bit 12. This is a lead for tests, not
a template for generating saved bytes. M 2161–2162,2773–2774,2821–2822
lists preconfigured images. D 1369–1377,1592–1602,1867–1892,1967–1981
also persists 32 KiB separately. S documents counters, time and game
records but does not locate them electrically. Keep EEPROM, backup
and RTC distinct. Trace score retention per program (U-6043).

## 5. Cabinet I/O

**S pp. 2–5,10,22–23 (official connectors), M 129–173,1063–1073,
1236–1254,1498–1554,1612–1634, G 65–173, D 321–336, I 88–191,368–409.**
The 315-5649 sits at 00400000 on the CPU side. The following offsets
are byte addresses. A word transfers the low byte. Switches close low.
The two implementations agree on the base, port spacing, ordinary
inputs and direction sense. Use G for extended modes (single-source).

| Offset | Function and bit order from bit 0 |
|---|---|
| 01,03 | A,B read P1,P2. Switches 1,2,3, harness-specific fourth line, down, up, right, left. |
| 05 | C reads coin 1, coin 2, Test, Service, Start 1, Start 2, game select, pause. SW1/SW2 on board duplicate Test/Service. |
| 07 | D output. Bits 0–1 feed coin meters. M treats 2–3 low as lockouts. CN25 has four reserved outputs. Check connector population before exposing lockouts. |
| 09,0B | E,F extension, CN32 and CN21. Direction and panel determine input versus output. |
| 0D | G digital input or counter window. CN20 is an extension input. |
| 11 | One direction bit per port A–G. Reset to inputs, one selects input. Output writes retain latches. |
| 13,15 / 17,19 | Transmit / receive on two serial channels. CN18 is the serial connector. |
| 1B | Serial status. Candidate bit pairs from low to high are TX full, RX full, framing and other errors. G forces a value. No timing evidence from it. |
| 1D | Mode. Bit 7 selects counters. Bits 5,4 and 3–0 are satellite, loopback and station candidates. |
| 1F | CN19 analog mux. Write channel 0–7 in bits 2–0, read a byte then advance modulo eight. |

M repeats the window at +20. D admits through +7F but its simplified
port decode folds unrelated offsets. G reads an output latch, I combines
the external levels with the driven value and reads back direction.
Use G for port output readback and the +20 mirror from M. Retain the
difference for testing, including direction readback (U-6061). Reads
for inspection must never advance a mux.

- **JAMMA.** S pp. 3–5,22–23 puts the two coin inputs on 16/T, Test
  and Service on 15/R, starts on 17/U, controls on 18–24/V–b and
  select/pause on 26/d. In individual mode coins 3/4 use 25/c.
  The generic fourth button in M is no evidence for a standard fourth
  action on those pins. Meter outputs are 8/J. The BIOS assigns credits.
- **Two six-button panels or four three-button panels.** CN21 pins
  3–5 and 7–9 carry buttons 4–6 for P1 and P2 (F bits 0–2,4–6).
  Alternatively CN32 pins 1–8 and CN21 pins 3–10 serve P3 and P4,
  in the same order as A/B with Start at bit 3. These harnesses
  contend for F. Select one physical wiring.
- **Mahjong and hanafuda.** M 282–317,1661–1950,4363,4378,4406
  drives rows active-low on E, returning selected columns at A/B,
  low winning for simultaneous selections. Its joystick fallback
  conflates E direction and panel selection. Keep the matrix and
  harness separate (U-6062).
- **Trackball, dial and analog.** M 188–194,231–237,1952–1978,4404
  suggests four 16-bit counters read high then low at G, selector bits
  2–0 incrementing modulo eight. A write with bit 7 low rebases counts
  in that model. Technical Bowling is a two-axis lead. G 84–90,148
  omits the reset. S p. 5 lists dial, control ball and VR separately.
  A rotary encoder and a potentiometer need different sampling (U-6062).
- **Light gun and hammer.** S p. 2 labels CN27 trigger. For a beam
  device test SMPC EXLE, VDP2 EXTEN bit 9 and HCNT/VCNT on an edge
  (T §7, V2 pp. 19,24). Critter Crusher/Tatacot
  instead expose encoded X/Y on A/B, a strike on C bit 4 and two
  digits via F (M 245–280,1636–1659,3052–3064, I 94–133). A pointer
  in a reference UI cannot establish the sensor technology (U-6062).
- **Serial and payout.** S p. 2 also lists MIDI out on CN22.
  M 13–30,319–324,1302–1311,1411–1418 reports microphone, link,
  dispenser and hopper uses. Bit 7 of D drives the hopper in that
  wiring. No fabricated serial-ready state or guessed payout rate
  (U-6063). Camera and printer requirements are separate (§7).

## 6. Cartridge devices and protection

A populated ROM socket, address decoder, stream processor and auxiliary
sound board are independent facts. **Plain** means neither of the two
stream interfaces is assigned in the cited revision. This classification
does not rule out a PAL, alternate wiring, firmware checks or a cabinet
dependency. The evidence below is single-source M, with B as an inventory
cross-check. C 22–27,49–101 does not model either complete stream chip.
Do not use a game-specific response as an oracle.

### Inventory by observed interface

| Population | Sets or releases and diagnostic distinction | Evidence |
|---|---|---|
| 315-5881 | Astra Superstars (317-5040-COM), Elan Doree (5043), Final Fight Revenge 1.000 and 1.100 (5049). Exercise text, textures and startup respectively. | M 327–339,2200,2339,2355,2374,4355,4368–4370. B 512–516,873–877,1602–1606 |
| 315-5881 | Radiant Silvergun (5041), Steep Slope Sliders (5042), Tecmo World Cup '98 and World Soccer '98 (5039). Check game start, portraits and in-play movement respectively. | M 2633,2824,2857,2873,4388,4394,4474–4475. B 1288–1292,1448–1452,1584–1588. B gives Silvergun a special category, M identifies the device. |
| 315-5838 | DecAthlete 1.000 and 1.001. Both use a bank-relative data port. | M 2256–2283,4472–4473, B 757–789 |
| Related 317 variants | 0229 for Name Club and vol. 2, 0230 for Pooh 2/3 and Nightmare Before Christmas, 0231 for LoveLove 1/2 and Sony Creative 5/6. Later Name Club 3/4 and Disney lack that assignment in M. | M 1334–1358,3813,4094–4102,4452–4458,4464–4468 |
| Plain | Die Hard Arcade / Dynamite Deka, Columns '97, Puyo Puyo Sun, Mausuke, Karaoke Quiz Intro Don Don!, Sand-R and its Treasure Hunt variants, Virtua Fighter Remix. | M 4358,4365–4366,4377,4380,4387,4395–4397,4471. B 592–596,794–815,1013–1017,1072–1076,1198–1202,1220–1273,1643–1647 |
| Plain | Cotton 2 **and Cotton Boomerang**, Shienryu (270° presentation), Purikura Daisakusen / Princess Clara Daisakusen (an action game). | M 4359–4360,4386,4393, B 607–630,1182–1186,1361–1365 |
| Plain with panel | Suiko Enbu and Golden Axe The Duel use six buttons. Virtual Mahjong and Pro Mahjong Kiwame S use panel wiring. Critter Crusher and Tatacot use the hammer. | M 4361–4362,4373,4378,4402,4406, B 644–648,1491–1495,1664–1668 |
| Plain with photo hardware | Print Club 2 Standard and numerous revisions. Explicitly absent parts on several 837-12765 boards. Check each release against the 317 group above. | M 3357–3370,3715–3834,4413–4458 |
| Other | Batman Forever has paired program lanes and Acclaim RAX sound. DaeJeon! SanJeon SuJeon has a distinct ROM data-line arrangement. Neither is assigned a 5881. | M 786–798,1362–1384,2166–2183,3026–3050,4357,4390, B 551–555,660–664 |
| Outside ST-V | Dead or Alive is Model 2A/2B with the related 0229 configuration. No ST-V cart assignment. Model 2 and Model 3 are separate systems even where I/O parts recur. | M2 6109,6241,7760–7762,7794–7795, M 129 |

### 315-5881 streaming decryption and decompression interface

**M 327–405,744–751,839–849,902–910,960–989,1287–1292,
P 157–221,789–846,954–1012.** This is an overlay on the final 16
bytes of CS1. Specify the externally visible protocol independently
of the stream transformation. Addresses refer to the big-endian SH
view, where the lower address of a longword holds its upper half.

| Address | Observed host transaction |
|---|---|
| 04FFFFF0 | Control longword. Bit 16 (bit 0 of first halfword) selects processing. Merge strobed lanes. |
| 04FFFFF4 | Retained port in M. No independent operation established. |
| 04FFFFF8, 04FFFFFA | Low then high half of a source **word index**. Writing either invalidates the current stream position. |
| 04FFFFFC–04FFFFFF | Write a stream parameter in the upper half. Enabled long reads consume two successive output words, first in the upper half. |

Source words come from the selected cartridge at 02000000 plus twice
the index. M reverses bytes within each source and result word at the
device boundary. Keep this distinct from normalizing a ROM file.
Writing the stream parameter also starts a fresh stream on demand.
M returns latches at other enabled ports. When disabled it substitutes
ROM for a zero latch. Treat that readback as provisional. M's ST-V
path consumes the stream directly. A dummy read from another host's
interface is not established here.

P models successive blocks, either uncompressed or expanded by line.
An 18-bit block descriptor carries a compressed flag and two dimensions
stored one below their counts (nine bits for byte width, eight for line
count). Compressed runs can use the prior line. Preserve block boundary,
bit residue, both lines and output phase across calls. A CPU read is
a request for output, not a random lookup by destination address.
M's long read has no lane test, and the overlay is installed on the
master's map. Narrow reads, access by other initiators, stall length
and enable changes during a block need measurement (U-6052).

### 315-5838 and 317-0229/0230/0231 decompression interface

**M 991–1046,1334–1358,1420–1424,4094–4114, Q 42–60,200–231,
280–288.** Treat these as variants with common host framing and
different internal word processing. The host supplies decoding tables.
There is no evidence here of a whole-cart decompression at load.

| Address relative to 02000000, 02800000 or 03000000 | Action |
|---|---|
| +007FFFF0 | Set the source word index, masked to 23 bits in Q. A write discards residual compressed bits. |
| +007FFFF4 | Mode halfword. Bit 7 clear restarts the code descriptor upload, set restarts the byte dictionary upload. |
| +007FFFF6 | Payload halfword for the selected upload. For a long write, mode takes effect before payload. |
| +007FFFF8, +007FFFFA | Read either half. Each requested half consumes two decoded bytes, earlier byte high. A full long consumes the first half first. |
| Absolute 04200000 | 16-bit control. Bit 1 selects decoded reads. Clear returns ROM at that bank's data aperture. M starts at 2, since DecAthlete can read without programming this first. |

M selects the source bank on writes anywhere in 02000000–037FFFFF.
The word index advances, while the actual byte address wraps within the
selected 8 MiB bank. The decoded stream is shared across read apertures.
The raw view instead follows the bank containing the read. Test those
as separate decisions (U-6053).

Q models 24 descriptor halfwords, paired as a length and alphabet base
(one byte each) followed by a starting code in a 12-bit space. The
dictionary is 256 bytes in high-first order. Variable-length prefixes
select a range and then a byte within it. Repeated trailing descriptors
need not create new ranges. A source change drops pending bits but
does not reload tables. Preserve partially uploaded tables, their
cursors, pending output and variant. Name Club's test and print path
exercise the device separately. Passing a display check says little
about printing. Keep the Model 2 host's first-read convention local.

## 7. Picture, sound and expansion boards

**Official S pp. 1–4,9, T §§4,6, V1 pp. 18–20, V2 pp. 16–24,43–46,
SCSP pp. 11,31–33,85–87,103–107.** Present 15.7 kHz RGB and sync on
JAMMA 12/N/13/P with ground 14. VDP1 writes the drawing buffer. VDP2
mixes the display buffer with backgrounds, priorities, windows and
colour calculation. TVMD selects width 320/352/640/704, 224 or 240
active lines per NTSC field and progressive, single- or double-density
interlace (LSMD 0,2,3). Double density yields 448 or 480 distinct rows
across a pair. Keep CRAM mode independent of resolution. Preserve
native line widths, blanking and field parity before cabinet rotation.

**Timing model** ([T timing](../saturn/timing.md#blanking-and-interrupts),
single-source for phase). At 427/455 normal dots per line, horizontal
blank starts at 320/352 and the vertical count steps at 347/375.
V-blank-in follows the last active row. V-blank-out precedes line zero
by a line. Progressive has 263 lines, interlace alternates 262/263.
A dark display can still generate interrupts. Neither a fixed 60 Hz
callback nor a vertical cabinet changes those clocks.

**Audio.** Keep all 32 slot streams, direct stereo sends and 128 DSP
steps per native sample. Deliver the sound CPU IPL and SCU request
separately. M 1273–1280 has two outputs. S pp. 2,4 shows VR1, CN24
line output and a single speaker pair on 10/L. Preserve L/R before
the cabinet's mono path. The analog matrix and gains are U-6071.
S explicitly warns that the System 32 line connector differs.

**Special populations (single-source M).**

- Batman Forever writes the high halfword at 04800000 to the RAX
  subsystem from either CPU (786–798,1362–1384,3044–3049). Its DSP
  program and samples are separate media. The return through SCSP
  versus a downstream mix is U-6071.
- Print Club and Name Club need capture, operator controls and a print
  transport beyond rendering (4094–4102,4413–4468). Keep exposure,
  image transfer, paper, busy, fault and completion observable as
  separate events when documented. No working camera/printer protocol
  follows from the set declarations (U-6070).
- Sport Fishing 2, also called Sports Fishing 2, retains a cart and
  adds EPR-18343, a controller 838-10834 with HD6437097 and YGR019B,
  MPEG board 837-10835 and Hitachi CDD-150SG. M maps 05800000–0589FFFF
  and routes disc sound to SCSP (1112–1116,1321–1331,3120–3179,
  4488–4490). Disc mechanics, MPEG and mixing need their own checks
  (U-6072). The retail CD command study is a starting point.
- Medal and satellite cabinets can add substantial hardware. Fantasy
  Zone's board has ROM-size, mode and address jumpers and a 315-5930
  GAL. Yatterman Plus lists an additional MC68360 board (4248–4326).
  Keep these separate from the normal slot selector and security
  interfaces. U-6063 covers communication and payout boundaries.

## 8. Behaviour and quirks

1. **Firmware geography does not set scan timing.** Exercise European
   firmware on the non-PAL path (§1).
2. **An odd-byte header and a packed alias can share a chip.** Verify
   the byte stride after each reload, including holes (§3).
3. **Slot and EEPROM pins share one write.** Observe a single resolved
   pin change. A port refresh at constant SK must not clock a bit (§4).
4. **Test has two entry paths.** Record the switch at reset and again
   after boot. An edit before Exit can be lost (§4).
5. **The harness reuses pins.** Never assert player four and six-button
   extension simultaneously (§5).
6. **A fixed DMA source can advance a stream.** Charge and consume
   actual bus beats exactly once, including a retry (§§3,6).
7. **Two read banks need not mean two decoder states.** Preserve the
   5838 source bank separately from the visible ROM address (§6).
8. **A field is not a complete interlaced picture.** Capture blank and
   parity before rotation or scaling (§7).

## 9. Known unknowns

See the [plan's measurement register](plan.md#measurement-register)
for U-6040–6043, U-6050–6053, U-6060–6063 and U-6070–6072.
Keep shared questions in the [Saturn ledger](../saturn/README.md#17-open-questions).

## References

- **S**, Sega Enterprises, [Sega Titan Video Game System Service Manual,
  420-6170-01](https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/STV%20Sega%20Titan%20Video%20Manual.pdf),
  printed pp. 1–23 (PDF 5–27). Official for this cabinet.
- **T**, [Saturn study and source key](../saturn/README.md#sources).
  In particular Sega ST-097-R5, ST-210, ST-169-R1, ST-013-R3, ST-058-R2,
  ST-077-R2 and Hitachi ADE-602-085C. See also [VDP1](../saturn/vdp1.md),
  [VDP2](../saturn/vdp2.md), [SCSP](../saturn/scsp.md),
  [SMPC](../saturn/smpc.md) and [CD](../saturn/cd-block.md).
- MAME contributors, [7713cf7196a5f412c206117ce2c0d01320e5379f](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/sega).
  Under `src/mame/sega/`, **M** `stv.cpp`, **MS** `saturn.cpp`,
  **MH** `saturn.h`, **G** `315_5649.cpp`, **P** `315-5881_crypt.cpp`,
  **Q** `315-5838_317-0229_comp.cpp`, **M2** `model2.cpp`.
  **L** [hash/stv.xml](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/hash/stv.xml)
  at the same pin. Numeric suffixes in citations are source lines.
- Mednafen Team, [1.32.1, f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ss).
  Under `src/ss/`, **D** `ss.cpp`, **I** `stvio.cpp`, **E** `ak93c45.cpp`,
  **C** `cart/stv.cpp`, **B** `db.cpp`, **DA** `sound.cpp`, **DS** `scsp.inc`.
