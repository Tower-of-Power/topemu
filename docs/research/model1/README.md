<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Model 1 hardware research

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `model1`
- Board: `crates/top-arcade-model1`
- Unknown range: U-5760..U-5799
- Scope: six titles, ten sets, single cabinet first. Optical link and motor control follow separately.
- Recommendation: start with *Virtua Racing* for its unflagged coprocessor program,
  then *Virtua Fighter* for the shared RAM and sound interrupt tests. See the [implementation plan](plan.md).

## Library and hardware boundary

**Product decision.** Use one **Arcade** entry under [ADR-0075](../../adr/0075-arcade-family.md).
Select the cabinet, program, peripheral firmware and board population by set.
*Virtua Formula* shares the racing controls but has distinct link firmware and
belongs to the `vr` archive family. No console or separate Model 1 library.

## Confidence and scope of evidence

Under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md), **Documented** means a
published description or model, `single-source` unless marked `official`.
**Verified on hardware** is reserved for a cited physical observation, limited
to the reported signal. **Cross-checked** requires independent agreement.
**Unknown** refers to [§10](#10-known-unknowns). Labels apply to the following
paragraph or table. Calculations use the cited nominal inputs. Numbers after
letters are lines in the [references](#references). Addresses, masks, command
codes and offsets are hexadecimal, sizes with units and bit positions decimal.

The PCB survey in [D] and reference behaviour are distinguished throughout.
No game, emulator or board was run. Comparing two revisions of one project
establishes a change in evidence only. No complete board behaviour met the
Cross-checked threshold. In particular a ROM identity proves neither the
correctness of a dump nor the timing of the device executing it.

## 1. What changes with the board

**Documented** [D 27–49, 70–124, 127–215, 218–294]. The memory PCB above
the CPU supplies V60 program and bank data, polygon models and optional math
data. The CPU PCB has **five** Fujitsu MB86233 TGPs. One behind 315-5464
serves requests from the V60. Two 315-5571 and two 315-5572 parts process
geometry for display. The V60 writes display lists independently of the
coprocessor FIFO. The CPU's 315-5465 handles decode and interrupts.

The video PCB below carries the 315-5422 depth sorter, 315-5423/24 raster
stages, 315-5425 with framebuffer control, and 315-5292 tile generator.
315-5483/84/85 participate in priority, palette bank and palette address
selection. RGB and sync leave this PCB. The survey associates two identical
table ROMs with the raster stages. The exact distribution of work between
the four geometry processors, their tables and these ASICs is **Unknown**
(U-5774, U-5780). Separate cabinets can add I/O, comm, motor, audio option,
digital sound or tracker boards (§§4, 9).

**Documented** [D 193–200, 1281–1285, 1306–1307, 1358–1359, 1409–1410,
1453–1454, 1501–1502, 1558–1559, 1619–1620, 1671–1672, 1725–1726, 1777–1778].
Each program below occupies 8 KiB. SHA-1 is over the supplied member.

| TGP part | Applies to | SHA-1 | Inventory qualification |
|---|---|---|---|
| 315-5571 | All, geometry pair 1 | `06760409d40f3d9117fd3e7c7ab62dfd70aa2a4d` | Unflagged |
| 315-5572 | All, geometry pair 2 | `d94a51eced65b0073fb39625927782bf264d271a` | Unflagged |
| 315-5573 | Virtua Racing, Virtua Formula | `72eedfcc799ec4c7534fd7415de6631087ff6731` | Unflagged |
| 315-5724 | Virtua Fighter | `8809d93d47593f808faca55161999677ac7a3eb0` | Bad dump |
| 315-5711 | Star Wars Arcade, Wing War, NetMerc | `d5c61ea6e4744f10170ea556068c248bd43bb111` | Bad dump |

**Unknown** (U-5770). [D0 1359–1360] instead lists
`9e21d3a07ffa315e0139483b664e3fa283ef4e06` for 315-5711, also flagged.
Keep the revisions distinct. A shared mask program can have different data
ROM populations, including empty sockets on NetMerc (§5).

## 2. Clocks, raster and interrupts

**Documented** [D 31–34, 146–151, 193, 260, 281, 486–500, 1811–1859],
[B 76–80], [C 519–550], [A 53–85], [I 133–150], [J 139–185].
These are the proposed clock inputs. The 36 MHz crystal shown on the video
board does not establish a divider to the reference dot rate (U-5761).

| Domain | Source and division | Consequence |
|---|---|---|
| NEC V60 | 32 MHz / 2 | 16 MHz, 656 clocks per nominal line |
| Coprocessor | 40 MHz input | Reference uses three clocks per cycle and estimates an extra cycle for floating results |
| Medium-resolution raster | 16 MHz dot clock | 656 dots × 424 lines, 496 × 384 active |
| Sound CPU, both MultiPCM | 20 MHz / 2 | 10 MHz each, PCM frames every 224 chip clocks |
| YM3438 | 16 MHz / 2 | 8 MHz, 144 clocks per FM frame [O 30–35] |
| Serial clocks | 16 MHz / 32 | 500 kHz RxC/TxC |
| I/O generation 1 / 2 | 32 MHz / 8 or 19.6608 MHz / 2 | 4 MHz or 9.8304 MHz |

**Verified on hardware** as reported by [A 55, 82–84] for the Model 1
audio board only, the CPU runs at 10 MHz and DAC byte and word clocks
measure 1.25 MHz and approximately 44.643 kHz. No per-revision sweep is cited.

**Documented** [D 945–957, 1832–1836]. Visible x = 0..495, y = 0..383 in
reference coordinates. A line lasts 41 µs (24.39024 kHz), a frame 278,144
dots or 17.384 ms (**57.524160147… Hz**). The 40 blank lines start at 384.
At that edge the comm board gets a vertical event if fitted. V60 source 1
requests service when enabled. Retain the fraction across frames.

**Documented** [D 803–968, 1021–1026, 1852–1859], [N 346, 542–590].
One pending bit per source, one CPU request line. E00002 masks a source
when its bit is one. The reference starts at FF, checks the mask when
raising and selects the lowest numbered pending source on acknowledge.
With PSW bit 18 enabled, save PSW then PC on the exception stack and fetch
the handler at the 4 KiB aligned SBR base plus four times (40 + source).
Acknowledge records the source. Software clears it separately at E00000.

1. Source 0 combines two periodic timers. A nonzero reload N gives N × 2048
   V60 clocks (128 µs per unit). Zero stops that timer. The reference reads
   whole units remaining. It stores a mode word without proving its functions.
2. Source 3 follows UART transmit-ready or receive-ready events and is checked
   on mask writes. `vf` enables it while draining sound commands. `swa` uses
   timer service instead. `vr`, `wingwar` and `netmerc` normally enable vertical
   service alone. A fixed line-192 interrupt as in [D0 857–890] misses this distinction.
3. **Unknown** (U-5761) are reset phase, pending versus masked edges, timer
   modes and same-tick priority with list selection, serial data and acknowledge.

## 3. Bus maps

**Documented** [D 180–205, 610–620, 779–800, 959–968, 985–1046, 1811–1817],
[N 12–53, 86–104, 542–554]. The surveyed QFP120 is a **µPD70615GD-16-S**.
The µPD70616 is a related V60 in a different package with extra modes.
Use 32-bit registers, a 24-bit external address, a 16-bit little-endian data
bus and separate program and I/O cycles. Reset PC FFFFFFF0 fetches at FFFFF0.
The even byte is low. Ranges are inclusive. Holes, additional aliases, open
bus, partial strobes and unused bank selects are **Unknown** (U-5760).

| V60 program space | Access | Device |
|---|---|---|
| 000000..0FFFFF | R | Low ROM, populated by repeats only on some sets |
| 100000..1FFFFF | R | Banked data, initially bank 0 |
| 200000..2FFFFF | R | Fixed byte-interleaved ROM where fitted |
| 400000..40FFFF | R/W | 64 KiB battery RAM |
| 500000..53FFFF | R/W | 256 KiB work RAM |
| 600000..60FFFF, 610000..61FFFF | R/W | Two 64 KiB display lists |
| 680000..680003 | R/W | List select/status and enable, §7 |
| 700000..70FFFF | R/W | Tile descriptors, scroll, windows |
| 720000, 740000, 760000, 770000 | W16 | Unresolved control, horizontal, vertical and sync selection respectively. No established effects |
| 780000..7FFFFF | R/W | 512 KiB character RAM |
| 900000..903FFF | R/W | 8,192 palette words |
| 910000..91BFFF | R/W | Three colour transfer tables |
| B00000..B00FFF | R/W | Comm board only, 4 KiB shared |
| B01000, B01002 | R/W8 | Comm enable and handshake respectively |
| C00000..C00FFF | R/W low | 2 KiB dual-port I/O RAM, byte i at base + 2i. Reference adds a read wait |
| C40000..C40003 | R/W low | Serial data then status/control |
| D00000..D1FFFF | R/W | Shared TGP RAM address repeated every two bytes |
| D20000..D3FFFF | R/W | Shared RAM low/high halves repeated every four bytes |
| D80000..D9FFFF | R/W | Result read / command write halves, same repeat |
| DC0000..DDFFFF | R | FIFO status, same repeat. FFFF in [D], meaning unresolved |
| E00000 | W8 | 10 clears all requests, 20 clears the last acknowledged source |
| E00002 | R/W8 | Interrupt inhibit mask |
| E00004..E00005 | W low | Low nibble 1 selects bank from bits 6..4, base 1000000 + bank × 100000 in assembled ROM |
| E00006..E00007 | W | Timer mode |
| E00008..E0000B | W | Two timer reload words |
| E0000C..E0000F | R | Two countdown words. Writes ignored in reference |
| F80000..FFFFFF | R | High program and reset window |

**Documented** [D 785–800, 1031–1037, 1805–1817]. Only the four Dxxxxx
blocks above also appear in V60 I/O space. Bank selectors 2 and F have no
observed bank change here. Bit 7 is seen on NetMerc. Start fresh battery RAM
at FF in the reference profile to allow `vf` ranking initialisation, except
where a factory region applies. Persist separately from the I/O EEPROM.

**Documented** [A 17–41, 114–137], [M 2–10, 447–483], [D 459–503].
The sound 68000 has a 24-bit big-endian address space. Low-lane ports
are odd bytes two addresses apart. The bank registers accept word writes.

| Sound 68000 | Access | Device |
|---|---|---|
| 000000..03FFFF | R | Program, including stack and PC vectors |
| 080000..09FFFF | R | Reference aliases program offsets 020000..03FFFF |
| C20000..C20003 | R/W low | 82C51 data at +1, status/control at +3 |
| C40000..C40007 | R/W low | MultiPCM A, §9 |
| C40012..C40013 | W | Effect unresolved |
| C50000..C50001 | W | A sample bank, bits 1..0 |
| C60000..C60007 | R/W low | MultiPCM B |
| C70000..C70001 | W | B sample bank, bits 1..0 |
| D00000..D00007 | R/W low | YM3438, A address/data then B address/data |
| F00000..F0FFFF | R/W | RAM aperture. Survey finds two 8 KiB chips, 16 KiB total |

**Unknown** (U-5790). A 64 KiB software aperture cannot prove 64 KiB of
physical SRAM. Probe 4000-byte spacing and JP5/6. Test the upper socket
alias independently of the catalogue's reload at 080000, especially for
single-member sound programs (§5). No further sound decode established.

## 4. Controls and settings

**Documented** [I 33–44, 76–81, 105–120, 133–154, 195–290],
[J 68–80, 112–126, 139–202, 282–374], [Q 64–178], [D 610–620, 1840–1847].
Run the I/O firmware on its own processor. The V60 sees a mailbox, not an
array of switches. A second 315-5338A is reported on the CPU side. The
reference bypasses that serial hop. Mailbox latency, ADC settling, EEPROM
organisation and retained bytes need measurement (U-5762).

| I/O subsystem | Local address space and wiring |
|---|---|
| First, 4 MHz Z80 | 0000..3FFF ROM, 4000..5FFF RAM, 8000..800F 315-5338A, C000..C003 MSM6253 ADC. A0 chooses inputs B/C/D or three DIP banks and switches ADC 0..3 to 4..7. A5/6/7 drive EEPROM data/select/clock, G7 reads data. E connects drive, F outputs. |
| Second, TMPZ84C015 | 0000..7FFF ROM, same 8000 block, 8040 board switches, 8080 DIP, 8100..810F FPGA, 8200..8203 ADC repeated at +4, E000..EFFF backup RAM, F000..FFFF RAM. Inputs A/B/C, D outputs, E drive/LCD data, F4/5/6 EEPROM select/clock/data, G6 ADC bank, G7 watchdog. Include CTC, SIO and parallel I/O around the Z80 core. |

**Documented** [Q 64–178]. At 8000, offsets 0..6 select ports A..G,
8 selects direction (one for input). Stage a serial byte at A, issue
commands at 9. Commands 00 and 01 set the low and high address bytes,
07 sends data there, 70..77 target the first eight bytes, 87 precedes
a receive. Read data at C. The constant 08 at D in [Q] is insufficient
evidence of acknowledge timing. [I 39, 136] describes a 93C45 and models
a 16-bit 93C46. Keep the 128-byte seed distinct from the main battery.

**Documented** [D 622–776, 1048–1259, 1862–1992]. Below, P/Q/R are
the three digital input bytes in order, active low. P2 = test, P3 = service,
P0 = coin 1. P1 = coin 2 where present, P4 = Start except on NetMerc.
Analog numbers are ADC channels. Centres and polarity are reference inputs,
not measurements of potentiometers.

| Set | Digital additions | Analog and outputs |
|---|---|---|
| `vf` | P5 Start 2. Q and R per player, bits 0..2 three actions, 4..7 down/up/right/left | Counters 0/1, start lamps 2/3 |
| `vr`, `vformula` | P5..7 and Q0 views 1..4, Q4/5 shift down/up | 0 wheel centred 80, 1 accelerator and 2 brake resting 30. Counters 0/1, start 2, views 3..6, leader 7 |
| `swa`, `swaj` | P5 Start 2, Q0/1 pilot actions, Q2/3 gunner actions, Q4 pilot view | 0/1 yoke X/Y, 2 throttle, 4/5 second stick X/Y, centred 7F. Reverse all except second Y. Start lamp 2, view 4 |
| `wingwar`, `wingwaru`, `wingwarj` | One coin, views as racing, Q4/5/6 gun/missile/smoke | 0 reversed X, 1 Y centred 80, 2 throttle from 01. Start 2 and view lamps 3..6 |
| `wingwar360` | Two coins, no view switches, R for controller replies | Reverse Y instead of X. Throttle via drive command AF. Start 2 and warning 3 |
| `netmerc` | One coin, Q0/1/2 trigger/thumb/headset holder | 0 and 2 reversed X/Y centred 7F. Motor 2 and lights 3..5. Tracker separate |

**Documented** [D 407–453, 945–955, 1039–1046, 1873–1905, 1930–1965],
[L 27–37, 63–125, 185–277, 297–318]. Racing and Wing War configurations
add the optical comm board. B01000 bit 0 releases reset. B01002 bit 0 holds
the local flag while bit 7 reads the inverted peer flag. The comm Z80 sees
0000..7FFF program, 8000..9FFF local and C000..FFFF repeating shared RAM
every 4 KiB. I/O 00..1F selects the MB89374 link controller, 20..2F DMA,
40..5F sync, 60..7F handshake. Sync bit 1 enables vertical IRQ vector EF,
link IRQ uses FF. [D] reports 4 MHz and [L] 8 MHz. **Unknown** (U-5763)
are clock by revision, framing and DMA arbitration.

**Documented** [D 298–404, 712–776, 970–982, 1953–1992]. The separate
steering motor PCB has a 4 MHz Z80, 8 KiB SRAM, 64 KiB program, clutch
outputs and two sets of weight and start-up checks. R360 has a distinct
safety sequence. A simulated response cannot prove that a restraint is
closed (U-5764). NetMerc adds a Polhemus tracker modelled with a 16 MHz
386SX decoding 20 address bits, RAM 00000..03FFF and ROM F8000..FFFFF.
Six little-endian words at mailbox byte 80 are a pose lead. The reference
seeds them at reset. Live tracking and display timing remain **Unknown** (U-5765).

## 5. From sets to regions

**Documented** [D 1264–1807, 1862–2009], [AH 13–16], [I 105–120],
[J 112–126], [L 82–93]. This is a layout for the pinned inventory, with
source lines for the exact member hashes. There is no common boot BIOS or
disk in these declarations. Every set includes the CPU-board group below.
Sizes in this section are hexadecimal bytes. Blank sockets do not imply
a physical bus value. Use the complete recipe for the selected row even
when a parent supplies some members.

| Shared region | Size | Assembly [D 1264–1285] |
|---|---|---|
| `copro_tables` | 40000 | Two 20000 parts, low and high 16-bit lanes of little-endian 32-bit words |
| `other_data` | 80000 | Two such pairs at 0 and 40000 for geometry reciprocal and inverse-root tables |
| `other_other_data` | 20000 | One little-endian 16-bit raster table, one identity for the duplicated part |
| `315_5571`, `315_5572` | 2000 each | One little-endian program each, §1 |
| `tgp_copro` | 2000 | One raw program selected by set, §1. Racing declarations lack the explicit 32-bit region annotation. Fetch little-endian words [C 60–88] |

**Documented** [D 1287–1807]. `maincpu` is 2000000 bytes erased to FF.
X is a pair of 80000-byte even/odd members at 200000. Each bank is
another such pair starting at 1000000, then every 100000. H is two linear
20000-byte members at FC0000 and FE0000, L is one 80000-byte member at
F80000. A repeat at zero is explicit in the table. No other low copy.

`polygons` uses pairs of 200000-byte members in 16-bit lanes at +0/+2,
one pair per 400000, little-endian. Column G gives populated pairs and
region size. `copro_data` is four 80000-byte lanes at +0..3 in 200000
little-endian bytes where present. Keep the absent and zero-filled cases
distinct. `m1audio:sndcpu` has size C0000, swap bytes within each word.
S1 loads 20000 at zero, S2 adds 20000 at 20000, S3 loads 80000 at zero.
A plus repeats the first 20000 of the last member at 80000.
`m1audio:pcm1` and `m1audio:pcm2` each reserve 400000. A/B counts
consecutive raw 200000-byte members from zero.

| Set | Parent | Main, banks | G | Copro data | Sound, A/B | Device profile and differences | [D] |
|---|---|---|---|---|---|---|---|
| `vf` | — | X H, 4 | 4/1000000 | absent | S2+, 2/2 | I-B | 1287–1331 |
| `vr` | — | X H, 4 | 4/1000000 | four | S1, 1/1 | I-A, link A, EEPROM seed | 1339–1388 |
| `vformula` | `vr` | X H, 4 | 4/1000000 | four | S1, 1/1 | I-A, link B. Replace X, H and bank 0. No declared racing seed | 1390–1439 |
| `swa` | — | X L repeated at 0 and 80000, 0 | 3/C00000 | four | S1+, 2/2 | I-B, digital sound | 1442–1488 |
| `swaj` | `swa` | X L repeated at 0 and 80000, 0 | 3/C00000 | four | S1+, 2/2 | I-B, replace X and L, smaller digital sound region | 1490–1536 |
| `wingwar` | — | X H repeated at 0, 3 | 4/1000000 | four | S2+, 2/2 | II-W, link A | 1539–1589 |
| `wingwaru` | `wingwar` | X H repeated at 0, 3 | 4/1000000 | four | S2+, 2/2 | II-W, link A. Replace H and first sound program member | 1600–1650 |
| `wingwarj` | `wingwar` | X H repeated at 0, 3 | 4/1000000 | four | S2+, 2/2 | II-W, link A. Distinct H, same sound as US | 1652–1702 |
| `wingwar360` | `wingwar` | X H repeated at 0, 3 | 4/1000000 | four | S2+, 2/2 | II-W, link A. Replace H and bank 0, add motion controller | 1706–1761 |
| `netmerc` | — | L repeated at 0, 3 | 3/1000000 | zero fill | S3+, 2/1 | II-N, tracker and battery seed. A first member flagged bad | 1763–1807 |

**Documented** [I 105–120], [J 112–126], [L 82–93], [D 1386–1387,
1437–1438, 1468–1473, 1516–1521, 1758–1760, 1784–1806, 1862–1992].
Selected device programs load at zero. These SHA-1s disambiguate firmware
that shares the same archive name.

| Profile | Set, region | Size | SHA-1 |
|---|---|---|---|
| I-A | `model1io`, `iocpu` | 10000 | `b65fdd0ad31794a565a0ca4dc67a3f16b329fd71` |
| I-B | `model1io`, `iocpu` | 10000 | `af0fe245eb9fa3c3c60e4b685f1e779f83d894f9` |
| II-W | `model1io2`, `iocpu` | 10000 | `3079397c7241c1a6f494fa310faff0989dfa04a0` |
| II-N | `model1io2`, `iocpu` | 10000 | `bf5b9aad99c0f8f5e262e0855796f39119d11a97` |
| Link A | `m1comm`, `commcpu` | 20000 | `99014124e0324dd114cb22f55159d18b597a155a` |
| Link B | `m1comm`, `commcpu` and `vformula` region `commboard` | 20000 | `0cd0983cc8b2f2d6b41617d0d0a24cc6c188e62a` |
| Racing | `vr`, `ioboard:eeprom` | 80 | `17687fedf1578e977cae4e7c3f5c00cad4aa490d` |
| Tracker cabinet | `netmerc`, `nvram` | 10000 | `411134c1e6307f2e32c3b4b372597b45b14a9834` |

- Both Star Wars sets load `dsbz80:mpegcpu` (20000) and two 200000 parts at
  0 and 200000 in `dsbz80:mpeg`. The latter reserves 800000 in `swa`,
  400000 in `swaj`. Identical members do not imply identical region digests.
- R360 reserves 400000 for `controlboard`, with 20000 at zero and 8000 at
  20000. The racing motor firmware described in §4 has no separate load in
  either racing set. Do not assign the R360 images to that board.
- `netmerc` interleaves two 4000-byte lanes into `polhemus` (8000).
  The questionable PCM A member is `ba59caac5f5a80fc52c507d8a47f322a380aa9a1`.
  Preserve its warning even when the bytes match (U-5790).

## 6. Fujitsu MB86233 and the V60

### Word spaces and handshake

**Documented** [T 13–179], [F 60–180], [D 779–782, 1016–1019, 1031–1037],
[B 88–107]. The DSP uses independent **32-bit word** spaces. These are
the game coprocessor connections. Do not assign them to all five chips.

| Space | Word addresses | Behaviour |
|---|---|---|
| Program | 0000..07FF | 2,048 instructions, also available to program-data moves |
| Data | 0000..00FF, 0200..03FF | Two local RAM ranges |
| Data | 0100 R, 0400 W | Consume one request, publish one reply |
| I/O | 00/01, 08/09, 10/11, 18/19 | Four independent address/data pairs into the same 8,192-word RAM |
| I/O | 20..23, 24..27 | Quarter-turn sine family and angle lookup |
| I/O | 28..29, 2A..2B | Reciprocal and inverse square root coefficient pairs |
| I/O | 2E W, 8000..FFFF R | Select data ROM page and read within it |
| External register file | 0 W | LED output lead, no verified pin assignments |

1. On a V60 FIFO write, the low half stages data and the high half submits
   one word. On a read, the **low** half removes a reply and retains the
   upper half. Reading high twice must not consume two replies. Model each
   direction as 16 words provisionally. Empty reads wait for a producer,
   full writes apply backpressure. Preserve a blocked transaction across
   scheduling and restore. Actual depth, status, byte cycles and timing are
   **Unknown** (U-5771).
2. V60 shared RAM reads fetch halves at the current address. Writes merge
   enabled bytes in two latches and commit together on the high half.
   Address bit 15 requests increment after high read or write. Only bits
   12..0 index RAM. Thus 9FFF accesses the last word then wraps the index
   to zero. This port and the FIFO have different read side effects.
3. DSP RAM data accesses advance their own address after transfer. Bit 18
   selects stride four instead of one, retaining the chosen component of
   successive tuples. [T0 157–173] instead forces address bit 12 and steps
   by one. Test four interleaved walks and concurrent CPU writes before
   attributing any `vf` collision error to the program dump [D 10–13]
   (U-5772). Debug reads never advance a port.

**Documented** [T 183–292], [D 208–215, 1264–1279]. The 64K-word math
table has four 4000-word quarters. Sine uses a 16-bit turn, advancing a
quarter per port, reflecting alternate quadrants and changing sign at the
half turn. The angle unit uses three signs for octant selection and the
fourth operand's low half clamped to 3FFF for the second quarter. The
reference adjusts suspect entries. No silicon correction is established.
Reciprocal uses input bits 22..10 and the port low bit to select a pair in
quarter three, adjusts the returned exponent by 127 minus the input exponent
and applies the input sign. Inverse root uses bits 23..11 with the top
index bit inverted, quarter four and exponent adjustment 63 minus half the
input exponent rounded down. The first coefficient has sign cleared.
The data ROM window replaces the page register's low 15 bits with the
window offset and wraps to the populated word count. Empty socket reads,
table endpoints and corrections are **Unknown** (U-5773).

### Instruction contract

**Documented** [B 26–58, 76–107], [C 60–88, 197–276, 557–726].
PC, SP and the four return addresses are 16-bit. The arithmetic registers
A, B, D and product P hold 32 raw bits. Register selectors 10, 13, 19, 1C
respectively refer to those complete values. The next two selectors in
each group access exponent and signed mantissa. Preserve sign independently
of exponent. Status includes D zero/sign (bits 1/3) and terminal count
flags (30/31). Initial PC, bases, indices, increments and arithmetic data
are zero in the model. Mode, repeat count and both loop counters start at one.

| Selectors | Meaning |
|---|---|
| 00/01, 02/03, 05/06 | Two 16-bit bases, indices and steps respectively |
| 08, 0A, 0C/0D | SP, circular-address size, two 8-bit counters |
| 1F, 20..2F, 34, 3C | Shift count, external register file, repeat parameter, mask |

**Documented** [C 557–610, 726–1230]. The major operation is bits 31..26.
The following is the evidenced subset. Unsupported combinations and pipeline
hazards remain **Unknown** (U-5775).

| Major | Fields and effect |
|---|---|
| 00, 07 | Pair-load A and B, or transfer one value. Bits 25..21 select concurrent ALU work, 20..18 routing, 17..9 and 8..0 operands. Pair routes 0/1 read data and I/O, 3/4 select the second RAM bank for B/A respectively. Single transfers connect RAM, I/O, program reads and registers. Route 7 uses bits 17..15 to select register transfers. |
| 0D | Subfield 19..17 = 5 writes mode, including conversion rounding |
| 0E | Bits 25..24 select low 24 bits of P or a sign-extended 24-bit immediate into A, B or D |
| 0F | ALU 24..20 and control 19..17. Subtype 0 clears selected A/B/D via bits 2/3/4. Subtype 2 repeats the following instruction using an 8-bit count, bit 15 choosing register over immediate |
| 10..1F | Signed 24-bit literal to register selected by bits 29..24 |
| 2F, 3F | Condition 24..20, subtype 19..17, low 16-bit target or operand. Bit 30 inverts. Subtypes 0/1 branch, 2/3 call, 5 return, 6 conditional load. Odd branch/call forms take indirect targets |

A nine-bit memory operand with top bits 00 gives a seven-bit address.
01/10 add the low seven bits to base plus index, 10 also advances by the
step. With 11, bit 5 omits the base and bit 6 masks the index to 3 plus
the size field's low three bits in width. Advance by the signed low five
bits. Each path uses its own registers. Conditions 00/01/02 test D zero,
nonnegative or nonpositive, 0A..0C and 12 test GPIO, 10/11 test counters
at one, 16 is unconditional. Simple counter branches decrement nonterminal
counts. Calls save the following PC. A stalled read retries at the same PC.

**Documented** [C 268–554, 814–979, 1022–1061], [R 2–39, 60–125].
ALU 00 leaves arithmetic idle. 01..04 select AND, OR, XOR with A or
complement D. 16..19 shift D logically or arithmetically right/left.
1A/1B add/subtract A using 32-bit integer arithmetic. Keep raw bits for
fixed-point work. No universal binary point is established.

- Floating 05 compares D with A, 06/07 add/subtract, 08 multiplies A by B
  into P. 09/0A accumulate or subtract the **old** P into D while producing
  another product. 0B takes absolute D, 0C adds P, 0D copies old P to D
  during multiply, 10 divides D by A, 11 negates, 13/14 add/subtract A
  from B. Sign tests treat both floating zeros as zero.
- 0E converts signed integer to float. 0F converts back with mode bits 2..1
  selecting nearest with halfway away from zero, up, down or toward zero
  in [C]. A transfer can overwrite an integer result while floating writeback
  follows the transfer. Test destination conflicts explicitly.
- **Implementation choice.** Use integer-backed `top-softfloat` binary32,
  separate multiply and add rounding, and an explicit halfway-away conversion
  path. IEEE nearest-even alone does not supply that conversion. Preserve
  exceptions, signed zeros and raw operands for tests. Silicon precision,
  denormals, invalid conversions and flags are **Unknown** (U-5775).

### LLE and HLE

**Recommendation** from [D 5–13, 193–215, 1819–1828], [T 120–179],
[V 1466–1625] and §1. Run the supplied 315-5573, 315-5724 or 315-5711
program on `top-mb86233` from M1. The program itself defines FIFO command
lengths, state and results. A single high-level command dictionary risks
consuming the next command as an operand when programs differ. No substitute
command table or firmware patch is proposed. Require the exact flagged
digest and expose that qualification. Compare both racing sets with the
same program and distinct V60 code, then isolate the shared 5711 against
three different data populations.

**Exact model.** Execute both 315-5571 and both 315-5572 instances too.
Bind all programs and tables in the fingerprint. Establish routing, clocks
and intermediate results (U-5774) before admitting a board. The list
description below gives test inputs and expected observations for that
pipeline. The deterministic software rasterizer models its video output.
Missing geometry evidence blocks the milestone.

Under the [fast-path policy](../../process/FAST-PATHS.md),
TGP HLE or faster rasterization can only follow the working exact model.
Derive each shortcut from that model, guard its inputs, fall back on any
guard failure and compare both paths on the same inputs. Never select one
by title. Exact runs with every shortcut off.

## 7. Display lists and polygons

**Documented** [V 23–36, 1353–1385, 1466–1625, 1627–1735, 1892–1901].
Each page holds 4000 hexadecimal 32-bit slots, low half first. At 680000
bit 6 selects page 1 when set. With bit 2 clear it follows bit 3. With
bit 2 set the reference toggles bit 6 on odd frame boundaries. Readback
forces bits 4 and 5 high. The low five bits of 680002 must all be one to
process a list. A skipped picture still has upload side effects. Exact
latch, busy and page transition times are **Unknown** (U-5780).

### Command stream

**Documented** [V 1129–1319, 1407–1625], [H 99–102, 200, 345]. Counts
below are **decimal 32-bit slots after the opcode**. Floating fields use
binary32 in the reference. Begin with the identity transform.

| Code | Slots | Payload |
|---|---|---|
| 00 | 0 | Padding |
| 01, 41 | 3 | Colour pointer, polygon pointer, record limit. Below or above the HUD respectively |
| 02 | variable | Direct screen-space strip, below |
| 03 | 7 | Control then centre X/Y, left, lower screen edge, right, upper edge. Use signed low halves for coordinates and convert Y to 422 − Y (decimal) |
| 04 | 2 + N | Colour address starting at 40000, N − 1, then N low-half colour descriptors |
| 05 | 2 + N | Polygon address starting at 800000, N, then N full words. Reference wraps writes at 8000 words |
| 06 | 2 + N | First material index, N, then N words, low byte first diffuse, ambient, specular, power |
| 07, 08 | 1 | Mode words. 07 bit 0 provisionally enables highlights, 08 effect unresolved |
| 09 | 2 | X and Y zoom, each scaled by four |
| 0A | 3 | Light direction XYZ, normalised |
| 0B | 12 | Three XYZ basis columns followed by XYZ translation |
| 0C | 2 | Horizontal and vertical view offsets |
| 0F | 0 | End list and flush pending objects |

**Documented** [V 856–989, 1028–1058, 1105–1128, 1129–1319].
Object pointers count 32-bit words. Bit 23 selects uploaded polygon RAM,
otherwise use model ROM. Two XYZ triples seed an edge (A,B). Each further
record has ten words, flags, normal XYZ and two new points C,D. Type bits
1..0 zero end the strip. A zero limit relies on this marker. For a face,
walk B,A,C,D. Bits 9..8 choose the next edge. Mode 0 replaces both points
without drawing, 1 keeps A and pairs it with C, 2 takes C,D, 3 takes D,B.
Advance the edge even after culling. Bit 12 advances the colour pointer
before lookup. Bound every read by the actual region.

Direct strips start with a colour pointer and two groups of one unresolved
word plus XYZ. A record begins with flags, luminosity and an unresolved
word. Type 2 adds XYZ once, duplicates that point and uses its Z. Types
1/3 add XYZ, sort depth and another XYZ. Counts including flags are six
or ten slots. A zero type consumes just the flag slot. Use the same edge
links. Direct X/Y are offsets about the centre, with positive Y upward,
even for Z = 0. No perspective divide or frustum test applies. Clip to
the viewport. Unresolved fields and malformed stream behaviour are U-5780.

### Behaviour and quirks

1. **Documented** [V 38–93, 627–798, 988–1041, 1755–1762]. Transform
   positions by the basis and translation, normals by the basis alone.
   Cull a positive oriented determinant of B,A,C unless bit 14 is set.
   For positive Z, divide X and Y by Z, scale by zoom, add view offsets
   then add X to centre X and subtract Y from centre Y. Clip against
   bottom, top, left and right planes through the eye. Interpolate crossings
   before projecting them. Near-plane rules remain **Unknown** (U-5781).
2. **Documented** [V 535–559, 850–856, 1043–1058, 1180–1205, 1466–1526,
   1613–1625]. Sort by decreasing depth within a viewport, preserving
   submission order on ties. Paint later pixels over earlier ones. Bits
   11..10 select previous depth, minimum Z, maximum Z or zero. Min/max
   update the saved value. Start at zero and carry across objects in a
   pass. NetMerc's door behind a wall discriminates this from per-object
   reset. Direct records join the ordinary sort. Flush on viewport change
   and end. No per-pixel Z test is established (U-5781).
3. **Documented** [V 20, 95–216, 218–457, 1104–1108, 1252–1280].
   The reference walks edges with 16 fractional X bits and paints inclusive
   horizontal spans. Coincident endpoint pairs can represent a wire. Bound
   the line before stepping. Bit 13 gives moiré transparency, writing only
   where screen X and Y have equal parity. Holes retain the underlying
   pixel. A direct stippled face with colour index zero can alternate
   backdrop and scene. True blending, edge ownership, degenerate points
   and checker phase need captures (U-5781, U-5782).

## 8. Composition and display storage

### Lighting and palette transfer

**Documented** [D 1007–1008, 1838], [V 826–847, 961–968, 1033–1108,
1238–1263, 1387–1405, 1552–1576]. The palette stores red in bits 4..0,
green 9..5 and blue 14..10. For tile and backdrop output the reference
expands each to eight bits and halves it if bit 15 is clear. Polygon
shading uses the raw five-bit components instead.

1. Select the material with flag bits 20..17, adding 80 for bit 22.
   Divide diffuse, ambient and specular bytes by 255. Use one normal and
   one intensity per face. For unit normal N and light L, take ambient
   plus diffuse times the positive part of their dot product.
2. With highlights enabled and positive power, [V] adds specular scale
   times the positive part of the reflected Z component
   `2 × (N·L) × Nz − Lz` raised to 1, 2, 4 or 8 for powers 1, 2..3,
   4..6 or ≥7. This is a hypothesis from related hardware (U-5782).
3. Clamp intensity to 0..1, truncate after scaling by 255 and take the
   upper six bits. A colour descriptor's low ten bits select a palette
   word at 1000..13FF. Bit 10 forces full luminosity (3F). Mode 01 in
   bits 11..10 rotates RGB to GBR on odd frames. For direct polygons
   instead take half the luminosity word's top byte, capped at 3F.
4. Index transfer RAM in **words** from 910000. R, G and B start at 0,
   2000 and 4000. Within a channel use the component times 100 plus
   six-bit luminosity. Output bits 7..3 of that entry, expanded to eight
   bits. Keep transfer RAM writable and distinct from list colour data.

### Tile generator and HUD

**Documented** [S 37–101, 233–355, 356–519, 522–552], [D 287–291, 1830],
[V 1769–1803, 1863–1888]. Character RAM holds 16,384 writable 8 × 8
four-bit patterns, 32 bytes each. A row is two words with the leftmost
pen in the high nibble of the first word. Map storage at 700000 uses
these **word offsets**.

| Offset | Function |
|---|---|
| 0000..3FFF | Four row-major 64 × 64 maps, 1000 words each. Code bits 13..0 overlap palette group bits 14..7. Bit 15 selects category |
| 4000 + 200 × map | Per-line X offsets |
| 5000..5003 | X scroll, bit 15 selects line table |
| 5004..5007 | Y scroll, bit 15 disables. Even map bits 14..13 select pair mode |
| 6000, 6800 | Masks for maps 0/1 and 2/3 respectively, four words per screen line |

In normal mode sample (x − X, y + Y) modulo 512. Mask bits run high first
in groups of eight pixels, zero selecting the even map, one the odd map.
Pair mode 1 splits vertically by scanline, 2/3 horizontally by column,
with bit 9 of the corresponding displacement choosing sides. Test
line-scroll interaction separately (U-5783).

Start at palette entry zero. The reference requests opaque background maps
3 then 2, then low-category 1 and 0 with transparent pen zero. Paint the
sorted 01/02 batch, then high-category maps 3, 2, 1, 0 with pen zero
transparent. Command 41 allows radar marks over the HUD while cockpit
details can still cover them. The reference estimates a mask from final
pixel brightness. Actual priority inputs and transparent-pen behaviour
are **Unknown** (U-5783). Preserve pen, category and coverage through
composition so the priority rule can be tested independently of RGB.

## 9. Audio

### Serial path and board population

**Documented** [D 456–538, 541–590, 939–943, 1849–1859, 1907–1928],
[A 17–41, 53–85, 114–147], [U 663–787, 820–946], [W 11–65].
The surveyed 837-8679 carries a TMP68000N-10, 82C51, one YM3438 and
one 315-5560. Option 837-8680 adds **one more 315-5560** and DAC.
All ten reference configurations use both PCM devices at 10 MHz and one
FM device at 8 MHz. The socket survey identifies both boards on `vr`,
`vf` and Wing War. Its incomplete Star Wars inventory predates the
populated regions in §5. No distinct clock configuration was found.
Per-cabinet fit, mixing resistors, stereo routing and gains remain U-5790.

The V60 µPD71051 and sound 82C51 exchange serial bits in both directions.
At ×16 the clock gives **31,250 bits/s** (MIDI rate). In 8N1 a byte takes
320 µs. Honour programmed format, transmit enable and active-low CTS.
First control write after reset sets the mode, later writes issue commands.
Status bits 0..5 indicate transmit ready, receive ready, empty transmitter,
parity, overrun and framing errors. Reading data clears receive ready.
Drive sound **level 2** from receive ready and the main-side ready events
as in §2. No parallel command latch or YM-to-68000 interrupt is established.
Distinguish transmitter ready from the last stop bit leaving the pin (U-5791).

### MultiPCM and FM

**Documented** [P 4–36, 48–172, 175–215], [Y 52–66, 153–175, 540–635],
[A 22–40, 60–84, 114–137], [O 30–51, 498–539, 635–654].
Each Sega 315-5560 / Yamaha YMW-258-F has 28 voices and its own sample
bus. At +1 write data, +3 voice selector, +5 register selector. +7 has
no established function. Reads return zero in [P]. The low five voice
bits select four groups of seven, skipping 07, 0F, 17 and 1F. Handle
holes without indexing a voice. Bytes 000000..0FFFFF are fixed and
100000..1FFFFF select one of four 1 MiB pages, independently for A and B.

| Voice register | Effect |
|---|---|
| 0 | High nibble pan, low nibble effect send lead |
| 1 | Load sample header using this byte and register 2 bit 0 as bit 8. Retrigger if active |
| 2, 3 | Ten pitch bits from 2 bits 7..2 and 3 bits 3..0, octave in 3 bits 7..4 |
| 4 | Bit 7 starts or releases. Release rate F stops immediately |
| 5 | Attenuation bits 7..1, bit 0 selects immediate change over ramp |
| 6 | LFO rate bits 5..3 and vibrato depth 2..0 |
| 7, 8, 9 | Nibble pairs for attack/decay 1, sustain level/decay 2 and rate correction/release |
| 0A | Tremolo depth in bits 2..0 |

The 12-byte header at 12 × sample number starts with a big-endian
three-byte field. Low 22 bits give the start, bit 22 selects packed
12-bit over signed 8-bit data. Next are big-endian loop offset and
negated length in samples (65536 minus the stored word). Bytes 7..11
initialise registers 6..0A. Two packed samples take three bytes. Outer
bytes give the high eight bits, the middle byte's low then high nibble
supply their respective low four bits. Retain fractional phase through
interpolation and loop wrap. Older [P0 139–171] places tremolo at 7.
Register extensions, envelope curves and invalid slots need measurement
(U-5792). The Model 1 bank decoder belongs outside the chip.

Use `top-opn2`'s YM3438 profile. Preserve busy, timers, address latches
and six input clocks per slot. The existing public tick scale is Mega
Drive specific. Convert elapsed FM clocks at the adapter and mix its
stereo stream with both independent PCM streams on a rational timeline.

### Star Wars digital sound board

**Documented** [D 1468–1473, 1516–1521, 1920–1928], [Z 18–59, 96–99,
145–190, 195–274, 302–344]. Sound-board TX also feeds a further serial
receiver. Its ready line interrupts a separate Z80 (4 MHz estimate).
Program 0000..7FFF, RAM 8000..FFFF. Ports F0/F1 select serial data and
control. E0 stops, starts once or loops for 0/1/2. E2..E4 read position
or set start, E5..E7 set end, high byte first. Changes during playback
can latch the next interval. E8/E9 control volume and stereo. The reference
decodes MPEG Layer II at 32 kHz. Forwarding, actual clock, end boundary
and mix remain **Unknown** (U-5793).

## 10. Known unknowns

| Ledger | Evidence still needed |
|---|---|
| [U-5760](../../unknowns/U-5760-model1-decode.md) | Which ROM selects, mirrors and byte strobes respond outside the confirmed windows? |
| [U-5761](../../unknowns/U-5761-model1-timing.md) | What clocks, phases and mask rules control raster and timer interrupts? |
| [U-5762](../../unknowns/U-5762-model1-io.md) | How are mailbox bytes timed, analog channels calibrated and I/O settings retained? |
| [U-5763](../../unknowns/U-5763-model1-link.md) | Which comm Z80 clock, DMA timing and optical framing apply to each cabinet? |
| [U-5764](../../unknowns/U-5764-model1-drive.md) | Which commands, checks and responses belong to steering and R360 controllers? |
| [U-5765](../../unknowns/U-5765-model1-tracker.md) | How do Polhemus samples reach the mailbox and drive the headset view? |
| [U-5770](../../unknowns/U-5770-model1-programs.md) | Which 315-5711 and 315-5724 program hashes correspond to working silicon? |
| [U-5771](../../unknowns/U-5771-model1-fifo.md) | What are the true queue depths, status bits, transfer strobes and stall boundaries? |
| [U-5772](../../unknowns/U-5772-model1-ram.md) | How do the four RAM ports stride, alias and arbitrate against the V60? |
| [U-5773](../../unknowns/U-5773-model1-tables.md) | What values appear at table endpoints, exceptional exponents and empty data sockets? |
| [U-5774](../../unknowns/U-5774-model1-geometry.md) | How are the two 5571 and two 5572 processors clocked and connected? |
| [U-5775](../../unknowns/U-5775-model1-isa.md) | What are exact ALU latencies, special values, rounding and control hazards? |
| [U-5780](../../unknowns/U-5780-model1-lists.md) | When do page changes, uploads and mode words affect the display and what wraps? |
| [U-5781](../../unknowns/U-5781-model1-coverage.md) | How are depth ties, limits, near clipping, wires and shared edges resolved? |
| [U-5782](../../unknowns/U-5782-model1-colour.md) | Which material, luminosity, shade and stipple rules are implemented in silicon? |
| [U-5783](../../unknowns/U-5783-model1-priority.md) | Which pen, category and mask signals arbitrate between tiles and command 41? |
| [U-5790](../../unknowns/U-5790-model1-sound-map.md) | Which program and RAM aliases, sample sockets and analog routes exist by revision? |
| [U-5791](../../unknowns/U-5791-model1-serial.md) | How are UART clocks, ready edges, CTS and FM interrupt pins wired? |
| [U-5792](../../unknowns/U-5792-model1-multipcm.md) | Which register extensions, sample flags, rates and bank timing apply to the 315-5560? |
| [U-5793](../../unknowns/U-5793-model1-dsb.md) | What clock, command forwarding, stream boundary and mix does the digital board use? |

## References

MAME contributors, revision `163c0f30944484b8689670514e2d4e06ffbf1f40`.
The four labels ending in 0 refer to `mame0280`, commit
`ec9abd86c6c9029f67e9cf4908ef5426b78d3eab`, for historical comparisons only.
[D] includes Guru's PCB survey. [N] summarises the NEC Semiconductor
Selection Guide, October 1995. Number ranges in the text refer to source lines.

- [D] [mame/sega/model1.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1.cpp).
- [H] [mame/sega/model1.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1.h).
- [T] [mame/sega/model1_m.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1_m.cpp).
- [V] [mame/sega/model1_v.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1_v.cpp).
- [N] [devices/cpu/v60/v60.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/v60/v60.cpp).
- [B] [devices/cpu/mb86233/mb86233.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/mb86233/mb86233.h).
- [C] [devices/cpu/mb86233/mb86233.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/cpu/mb86233/mb86233.cpp).
- [F] [devices/machine/gen_fifo.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/gen_fifo.cpp).
- [I] [mame/sega/model1io.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1io.cpp).
- [J] [mame/sega/model1io2.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/model1io2.cpp).
- [Q] [mame/sega/315_5338a.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/315_5338a.cpp).
- [L] [mame/sega/m1comm.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/m1comm.cpp).
- [S] [mame/sega/segaic24.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/segaic24.cpp).
- [A] [mame/shared/segam1audio.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/shared/segam1audio.cpp).
- [AH] [mame/shared/segam1audio.h](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/shared/segam1audio.h).
- [U] [devices/machine/i8251.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/machine/i8251.cpp).
- [P] [devices/sound/multipcm.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/multipcm.cpp).
- [Y] [devices/sound/gew.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/devices/sound/gew.cpp).
- [Z] [mame/sega/dsbz80.cpp](https://github.com/mamedev/mame/blob/163c0f30944484b8689670514e2d4e06ffbf1f40/src/mame/sega/dsbz80.cpp).
- [D0] [mame/sega/model1.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/model1.cpp).
- [T0] [mame/sega/model1_m.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/model1_m.cpp).
- [V0] [mame/sega/model1_v.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/mame/sega/model1_v.cpp).
- [P0] [devices/sound/multipcm.cpp](https://github.com/mamedev/mame/blob/ec9abd86c6c9029f67e9cf4908ef5426b78d3eab/src/devices/sound/multipcm.cpp).
- [M] TopEmu, [MC68000 bus](../../../crates/top-m68000/src/lib.rs#L447-L483) and
  [CPU profiles](../../../crates/top-m68000/src/lib.rs#L783-L787).
- [O] TopEmu, [OPN2 slot clock and variants](../../../crates/top-opn2/src/lib.rs#L498-L539).
- [R] TopEmu, [integer IEEE 754 arithmetic](../../../crates/top-softfloat/src/lib.rs#L2-L39).
- [W] TopEmu, [8251A asynchronous interface](../../../crates/top-i8251/src/lib.rs#L11-L65).
