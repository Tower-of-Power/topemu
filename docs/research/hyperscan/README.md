<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel HyperScan hardware and software

**Scope, 2026-12-27.** Mattel K4386, the North American TV console sold
with X-Men in 2006, one K4429-style controller and six IntelliCards [M][L].
The [implementation plan](plan.md) proposes the slug `hyperscan`. No
reference row, issue tree, hardware verification or unknown range exists
for this survey.

**The first target is a firmware boot with an empty drive.** The firmware
remains in RAM after it starts a game. The disc supplies the program, two
pads share a serial interface, and one reader takes a succession of
rewritable cards. Booting an extracted program alone would miss the resident
services, media delays and card transactions that connect those parts
[S][F][B][M].

### How to read the evidence

This is a [clean-room](../../process/CLEAN-ROOM.md) survey of manuals,
schematics, published metadata and pinned behaviour reports. No firmware,
disc or card data was obtained, no reference was run and no console was
measured here. Source keys resolve in [§8](#8-references). Unless a
passage says otherwise, vendor claims carry `datasheet` within the scope
of the document, emulator and community findings carry `single-source`,
and proposed tests and interpretations are `unverified`. Calculations
inherit the confidence of their inputs.

| Rating here | Meaning under the project policy |
|---|---|
| `datasheet` | `official` within the stated scope of a vendor manual, instruction sheet or design drawing. A drawing describes a design, not every shipped board. |
| `hardware-verified` | `hw-measured` with an identified board and reproducible result. No finding below reaches this level. |
| `multi-source` | Corroboration across different kinds of evidence. Retain the individual official or single-source ratings. No claim of independent emulator `consensus`. |
| `single-source` | A reference implementation, published analysis or catalogue lead. Related ports count once. Tag tests accordingly. |
| `unverified` | `unknown`, including conflicts and unpublished measurements. Q numbers are local questions for M0. |

## 1. Board and processor

The sixth main-board design places a Sunplus SPG290A at U7, two external
SDRAMs at U5/U6, a parallel program device at U1 and a BA5901 motor
driver at U2. The CD servo is inside the SoC. The attached AV leads carry
composite video and left/right audio. The case exposes two controller
sockets, a scanner, LEDs and a USB expansion port. The SPG290 also has
LCD, SD, NAND, SPI and sensor interfaces. A pin function alone says
nothing about populated storage [B] sheets 2–7, [R] pp. 32–35, 53–55,
[M] PDF pp. 3–6 (`datasheet`).

### S+core 7

The SPG290A implements the single-issue seven-stage **S+core 7**. The
board target uses little-endian data and an AMBA AHB interface. Model
32 general 32-bit registers, link in r3, the CEH/CEL product or
remainder/quotient pair, loop counter, unaligned load/store combining
registers, status and condition flags including T, exception and debug
state. Compact operands usually name r0–r15. Distinguish user, kernel
and debug access. Cover integer ALU and flags, shifts, branches and
links, multiply/divide, pre/post-indexed transfers, compact stack
operations, control and cache operations, traps, sleep and exception
return [R] pp. 24–25, [C] pp. 11–22, 99–126 (`datasheet`).

**Instruction boundaries.** Read the containing aligned word. Bit 31
and bit 15 are format bits. A long instruction has 30 payload bits and a
five-bit primary opcode at payload bits 29–25. Each compact half has 15
payload bits and a three-bit primary opcode at 14–12. A long instruction
is word-aligned, a compact one halfword-aligned [I] pp. 5–6, [C] pp. 13,
35, 70–73 (`datasheet`).

| Bits 31,15 in the little-endian fetch word | Provisional execution [E] | Disagreement with [C] p. 70 |
|---|---|---|
| `00` | Two sequential compact instructions. PC bit 1 selects the half. Advance by two for each fall-through. | The table numbers the high half first. Check a branch to the second half separately. |
| `11` | One long instruction. Join the two 15-bit payloads, high over low. Advance by four on fall-through. | None found. |
| `10` | One conditional pair. T set selects low, clear selects high. Only the chosen operation has effects. Fall-through advances by four. | Figure 8-1 and Table 8-1 together label this the P-bit exception. |
| `01` | P-bit exception. | Table 8-1 puts the conditional pair here, T set selecting high. |

The asymmetric cases reverse together when the halfword order reverses.
Use [E] for the first little-endian vectors (`single-source`). Keep
the printed reading as a competing test expectation until an authored
pair with distinct effects and a fault handler settles Q1. Neither a
fixed six cycles per instruction in [E][A] nor Flick's one-cycle preset
[F] establishes pipeline timing.

**Caches and translation** (`datasheet` [C] pp. 33, 40–48, [R] pp. 24–25,
53–54). Separate 4 KiB instruction and data caches, two ways, 16-byte
lines, virtual indexing, physical tags, LRU and read allocation. The
fixed-MMU manual specifies write-through data with a four-word write
buffer. Test drain, line fill, lock and invalidate, including code loaded
by DMA. Reset selects fixed mapping with the write buffer off. The SoC
guide also describes full MMU support. Its use here, local instruction
and data store sizes, alias coherence and penalties remain Q2. Model the
guest caches even with a host interpreter.

### Clocks, interrupt entry and counters

| Clock | Evidence and consequence |
|---|---|
| Main | [B] sheets 6–7 show 27 MHz and 32,768 Hz references and several strap choices. [R] pp. 35–37, 47 gives PLLV selection 7 = 108 MHz. [F] reports that setting and undivided CPU/AHB on firmware boot, consistent with [D]. Use 108 MHz nominally (`multi-source`). 162 MHz is a chip ceiling. |
| Peripherals | [R] p. 35 gives programmable PPU and memory clocks, 27 MHz TV and SPU clocks, 48 MHz USB, PLLA at 67.7376 MHz and half that for the servo. Page 47 instead prints 67.6766 MHz alongside a 73.728 MHz option. [D] configures the servo device at 27 MHz. Actual divisors and startup phase are Q3. |
| Other oscillators | The timer/RTC path has a 32,768 Hz source. The reader has its own 13.56 MHz crystal [B][R] pp. 49–50 (`datasheet`). Battery retention is unverified. |

Use the later register guide for the chip. The 2004 preliminary sheet
[P] p. 2 gives a 6 MHz crystal, two PLLs, a 135 MHz ceiling and 16 interrupt
sources. [B] and [R] pp. 32–35, 167–170 supersede that combination for
this board.

1. Reset enters kernel mode at `9F00_0000` with interrupts disabled.
   The vector base takes the high 16 bits of the exception-vector
   register. General exceptions enter at base + `200` hex, debug at
   + `1FC`. A vectored IRQ adds its vector number times 4 or 16 to
   the general address according to VO. Preserve exception PC, cause,
   fault address where applicable and stacked mode/flag state for return
   [C] pp. 20–22, 27–38 (`datasheet`).
2. The peripheral controller has 40 active-high level sources. Pending
   low/high words are at offsets `00/04`, group priority at `08` and
   per-group priority at `10–1C`. Source index and CPU vector differ.
   SPU fast/beat/envelope use vectors 63/62/61, CD 60, time base 57,
   timers 56, TV blank 55, PPU blank 53, PPU coordinate 46 and I²C 39.
   The priority description covers four groups of eight but the pending
   set is wider. Test simultaneous requests and recompute shared levels
   after each acknowledgement [R] pp. 167–170 (`datasheet`), [D][A]
   (`single-source`, Q3).
3. Six 16-bit up-counters have control, mode, preload, capture/compare
   and count at offsets `00/04/08/0C/10`. Each selects 32,768 Hz or
   the common 27 MHz divided by `N+1` at `8821_00E4`. Separate gates
   are at `8821_006C–0080`. Timer mode reloads after `65536 − preload`
   ticks. [T] uses enable bit 31, IRQ enable 27 and write-one-to-clear
   flag 26. [R] pp. 42–44, 49–50, 186–189 mixes up the field prose and
   excludes divisor setting zero where [D] accepts it. Check those edges,
   capture, compare and PWM independently (Q3).

## 2. Memory and boot

Use hexadecimal bus addresses below. Retain the original virtual address
and cacheability for faults, timing and debugging. [R] p. 54 assigns
uncached and cached kernel windows starting at `8000_0000` and
`A000_0000`. [D] treats the low 29 bits as the device address, so
`A009_1000` reaches SDRAM offset `0009_1000`. This decoding shortcut
in the reference does not establish access rights or mirror widths.

| Bus address or base | Target and confidence |
|---|---|
| `0000_0000–00FF_FFFF` | 16 MiB SDRAM. Two 4M × 16 parts across D0–31 [B] sheets 5–6, [S][D] (`multi-source`). [D] repeats this throughout the 128 MiB aperture. [R] p. 32 allows SDR and DDR. Check fitted parts and high address lines (Q2). |
| `0801_0000–0806_FFFF` | Successive 64 KiB windows for PPU, JPG, TV encoder, LCD, SPU and CD servo [R] p. 54. |
| `0807_0000–080A_FFFF` | Memory interface (MIU), APB DMA, buffer controller, interrupts. Local-store DMA at `080C_0000`, block transfer at `080D_0000` [R] pp. 54–55, 149–166. |
| `0810_0000–0815_FFFF` | GPIO, SPI, SIO, I²C, I²S and UART [R] p. 55. |
| `0816_0000–0816_5FFF` | Timers at 4 KiB strides. RTC at `0816_6000`, watchdog at `0817_0000` [R] pp. 55, 186–195. |
| `0818_0000–081C_FFFF` | SD, flash controller, ADC, USB device and USB host [R] p. 55. |
| `0820_0000–0824_FFFF` | Pin configuration, clock gates, MPEG engine, second MIU block and ECC [R] p. 55. |
| `0A00_0000` | SRAM aperture [G] p. 21. [D] backs 16 KiB. [R] pp. 24, 53–54 variously mentions 4 KiB local storage, 64 Kbit SRAM, zero mapped SRAM and 8 KiB configurable LDM. Keep local stores distinct from bus RAM (Q2). |
| `0B00_0000–0B00_7FFF` | Internal 32 KiB boot ROM [G] pp. 20–21, [D]. [R] p. 54 has inconsistent high digits in its embedded-memory table. |
| `1E00_0000` and `1F00_0000` | External memory window and selectable boot window [G] p. 21. [D] repeats a 1 MiB image across `1000_0000–1FFF_FFFF`. Only the reset alias is supported by [S][F]. |

The peripheral allocations are `datasheet` address ranges. They do
not define every offset or the result of reading a hole. Mirror sizes
and disputed internal allocations above are `single-source`.

### From cold reset to the disc program

1. **Fetch.** Fixed reset at `9F00_0000` selects bus `1F00_0000`.
   Use the parallel NOR path for K4386 [C][G][S][D][F] (`multi-source`).
   [D] leaves an attempted internal-ROM start disabled. [F] saw no fetch
   there in its emulator trace. The silicon's first chip select and
   possible internal data reads still need a cold-start capture (Q4).
2. **Resident system.** The flash startup initializes the board and
   places the system image at `A000_01FC`, entering at `A000_1000`
   [S]. [F] reports resident service dispatch near `A000_0800` for
   disc, pad, time and card functions. Expect the logo and an insert-disc
   prompt with no media [M][S]. The precise initialization writes and
   service ABI are `single-source` leads.
3. **Application.** After disc recognition the system reads root
   `HYPER.EXE` to `A009_01FC` and enters at `A009_1000`. The entry
   is `0E04` hex bytes from the start. Treat the file as a flat,
   fixed-address S+core image, with space for vectors before the entry
   [S][D] (`multi-source` for addresses, `single-source` for the
   flat loading rule). The SDK's linker output
   format describes an intermediate object. No PE loader, retail ELF
   header, universal header check or relocation pass is established.
   [D]'s direct load skips the firmware. [F] reports IWL's first program
   loading a second executable at `A00A_4000`. Never special-case it.
4. **Failure paths.** Record lid-open, missing directory entry, short
   program, unreadable sector, retry and return-to-menu behaviour from
   firmware. Exact timeouts, file checks and secondary load rules remain
   Q4/Q5. Even the test-menu chord differs between [D] (Select) and
   [S] (Start). Do not synthesize the menu.

### Candidate firmware set

[D] lists one pair (`single-source`, SHA-1 metadata). [F] describes a
Rev 2.1 NTSC flash, without enough provenance here to bind that marking
to a specific hash. These are comparison identities only.

| Role | Bytes | Published SHA-1 |
|---|---:|---|
| Parallel system firmware | 1,048,576 | `560cb747e7193e6781d4b8b0bd4d7b45d3d28690` |
| SPG290 internal ROM | 32,768 | `3f65f8e88b1c5e9cbc8b39bb3228ebf616aced5a` |

[B] sheet 2 allows flash or mask ROM, has an SST39VF6401/6402 symbol
and a 1M × 16 boot-device legend. Even that legend implies 2 MiB.
Neither it nor the reference's mirror proves the populated capacity.
No separate **SPI flash**, selectable retail NAND boot, alternate
regional pair or additional required controller/servo image was
established in [B][D][S]. Keep custom USB/recovery firmware outside the
retail set. Verify part markings, bus width, chip select, alias extent,
internal ROM use and independent size/SHA-256 identities before approving
a firmware policy. See Q4.

## 3. Display and sound

### From tiles to composite video

1. **Compose.** The PPU renders to external RAM. Three background
   planes support characters or bitmaps. Use character-number and
   attribute tables for tiles, line addressing for bitmaps, indexed
   2/4/6/8-bit colour or direct RGB555 with transparency and RGB565
   where enabled. Tiles range from 8 to 64 pixels per dimension.
   Horizontal movement, compression, flips, palette bank and blending
   affect the final pixels. The two 512-entry palettes begin at PPU
   offsets `1000` and `1800`. Up to 512 sprite descriptors of eight
   bytes start at `4000` [R] pp. 66–70, 78–93, 102–106, [V].
2. **Resolve overlaps.** Larger depth wins among four depths. At equal
   depth put sprites above text, later sprite addresses above earlier,
   and text 3 over 2 over 1. Test transparent pixels before blending
   and all 64 blend settings [R] pp. 69–70, 90, [V]. The PPU exposes
   interrupt control/status at `+80/+84`, coordinate matches at
   `+88/+8C` and blank length at `+90`. A poll of the current
   line must progress during CPU wait loops [R] pp. 93–104, [V][F].
3. **Hand off.** Track producer and display pointers separately. [R]
   pp. 55, 61–64 and [D] place three TV buffer bases at `8807_0000`,
   `+4`, `+8` (256-byte aligned) and selection at `8809_0020`.
   [G] p. 22 instead gives MIU offsets `44/48/64`. [F] reports
   activity in that region too. Check which pointers and writes take
   effect at field boundaries (Q6). [D]'s direct RGB565 path for
   selectors 0–2, line duplication and PPU fallback for 3 are comparison
   behaviour only.
4. **Scan out.** TV mode and fade are at `8803_0000` and `+0C`.
   The TV encoder supports NTSC/PAL composite, 640×480 interlaced and
   640×240 or 320×240 in interlaced or progressive modes. The separate
   TFT interface is a chip feature. [B][M] show a TV product.
   [D] uses 27 MHz over 858 × 525 or 864 × 625 ticks and doubles
   the period in interlace. The undoubled durations imply 60000/1001
   or 50 Hz. Measure field parity, visible start, scanline reads and
   the relation of PPU completion to TV blank separately. [A]'s
   workload-dependent interval and [F]'s HVGA offset need Q6.

Ratings are `datasheet` for documented functions [R] pp. 66–110,
274–280, `single-source` for the emulator choices. **JPEG and MPEG-4**
have a register-controlled engine, memory buffers, table loading, start,
completion and interrupt state. In JPEG decode the caller supplies
parameters from the header. Check component sampling, dimensions, YUV
packing and transfer to the display path [R] pp. 317–322, 345–346.
Source **index** 33 maps to vector **30** [R] p. 170. The codec
chapter calls it interrupt 33. Probe pending bits and entry PC. [F]
saw no JPG or MP4 accesses in the reported windows of three games.
That observation cannot establish an absent engine or the encoding of
every movie (Q7).

### Audio and memory traffic

- **Voices** (`datasheet` [R] pp. 112–116, 121–145). The SPU has
  24 channels, with banks of 16 and 8. Separate attribute and phase
  memories hold sample and loop addresses, PCM/4-bit ADPCM mode, gain,
  pan, envelope, pitch and fractional phase. Track interpolation,
  attack/decay/sustain/release, per-channel end and interrupt status,
  beat and envelope events, master gain, compression and four-band EQ.
  Test stop, clear and restart as distinct events. [A] reports a
  low-nibble-first ADPCM path and an ADPCM36 block mode, but leaves
  looping incomplete. Predictor, rounding and loop history are Q7.
- **Streaming** [R] pp. 124–125, 129 describes direct software samples
  or a 16-deep FIFO with a threshold interrupt. [A] `single-source`
  additionally models unsigned mono or interleaved stereo 16-bit DMA
  from 1/2/4/8 KiB rings, half/wrap signalling on vector 63 and a
  54 MHz clock divided by one plus the programmed value. At 1223 that
  is about 44,117.65 Hz. Do not quantize this to CD-DA's 44,100 Hz.
  Verify both paths, underflow, mixing, clipping and analogue routing
  at the stereo outputs. [D] has no sound. [F] reports voice and FIFO
  playback and a mistimed boot sequence.
- **Bus load** (`datasheet` [R] pp. 149–166, 288–293). The four APB
  DMA channels support peripheral transfers of 8, 16 or 32 bits and
  word bursts. Distinguish block copies, local-store DMA, picture and
  sample fetches and the CD writer. A CPU store can race a DMA read
  or display latch. Save partial transfers and test visibility before
  and after each grant (Q2/Q3).

## 4. CD path

| Boundary | Working interpretation |
|---|---|
| Disc | [J] sections 3–4 describe a finalized single session, Mode 1 data first with possible audio tracks, ISO 9660 through level 2, no Joliet or UDF support in that driver. [P] p. 2 additionally advertises XA. Retail TOCs still need verification. |
| File discovery | [A] accepts one MODE1/2352 track and checks both an ISO primary descriptor at LBA 16 and UDF recognition markers. An ISO directory and UDF signatures can coexist. This importer requirement does not prove a UDF parser in firmware. Compare ISO-only and bridge media with the same root program [J][S][F] (Q5). |
| Sector | LBA 0 corresponds to absolute frame 150. A raw Mode 1 sector has 2,352 bytes, of which 2,048 are user data. Preserve MSF, track/index, Q subchannel, sector integrity and evidence of any reconstruction. A cooked ISO loses evidence [J][A][O]. |
| Guest DMA | [R] p. 293 specifies **2,368** bytes per frame. [CD] uses the programmed data length and 2,352 bytes for audio. Check the extra 16 bytes, byte order, ring end and IRQ cadence with canaries. Never infer subcode or padding contents from the size alone. |

**Servo sequence** (`datasheet` [R] pp. 288–293, `single-source` [CD]).
The CPU accesses a servo command interface at `8806_0000`, with address,
data and execute/busy at `+04/+08/+0C`. [CD] models disc identification,
speed changes, relative movement, Q reads and DSP program transfers in
24-bit units. The DSP control at `+44` separates reset, stop, pause,
seek and receive. The next three words hold BCD minute, second and
frame. Status at `+54` includes seek, overflow and data errors.
Bounds, current write pointer, frame size and count occupy `+60–70`.
The writer wraps, the count falls and the guide describes a zero-count
interrupt with read-to-clear status. [CD] signals per delivered frame
and simplifies readiness, seek and errors. Test counts one and two.

At 1× a frame arrives every 1/75 second. [CD][A] offer 1/2/4/8×.
The actual mechanism, settle time, retry policy and legal speeds
are Q5. Model lid, motor, focus/TOC, seek, stream, pause, error and
eject through observable status. Distinguish CD-DA (588 stereo sample
pairs per sector at 1×) from a game reading data into a software PCM
buffer. No retail title here has a verified CD-DA or XA track list.
Compare audio position, Q position and data DMA through a lid change.

## 5. IntelliCards and controllers

### One scanner for both players

Mattel calls the product **IntelliCard** [M][L]. The reader drawing is
by **Innovision Research & Technology** [B]. No Intellivision hardware
connection was found. X1 is 13.56 MHz. The small reader board exposes
gate, enable, supply, ground and data. [D] drives pulses on bit 1 at
`8820_0024`, reads the return at `8820_0068` and maps eight LEDs
to output bits 5–12 (`datasheet` for the drawing, `single-source`
for the mapping).

**Protocol finding.** Carrier frequency alone cannot establish
ISO/IEC 15693. [H] identifies a Topaz/Jewel-like Type 1 tag with
ISO/IEC 14443 Type A framing. [K][A] model short REQA/WUPA requests,
RID, READ, RALL, WRITE-E and WRITE-NE. The NFC Forum distinguishes
Type 1 (NFC-A) from Type 5 (NFC-V) [N]. Use the Type 1 command model
as a `single-source` working hypothesis. There is no demonstrated
15693 inventory exchange, NDEF requirement or certified tag identity
in these sources. Establish the air protocol and exact silicon by
passive capture and part identification (Q8).

[K] classifies falling edges by the preceding high interval in carrier
cycles. Below 500 means zero, 500–999 one, 1,000–4,999 advances a
response half-bit. A request begins with seven bits and can extend
to nine logical bytes. Responses are least-significant bit first with
a preamble, odd parity on payload bytes and a complemented CRC where
required. These thresholds describe the **emulator**. [F] shows
their sensitivity to CPU timing. [H] explicitly lacks hardware tests.
Measure turn-around, programming busy time, bad framing, field loss
and overlapping cards before claiming reader timing.

| Decimal offsets | Interpretation [K][A][H] (`single-source`) |
|---|---|
| 0–6, 7 | Seven-byte UID and a reserved byte. Preserve them on a save. |
| 8–9, 10–11 | Game and card identifiers. Preserve byte order. The catalogue's Marvel entry warns against assuming one integer convention. |
| 12–103 | Up to 92 bytes for title-defined state. Together with both IDs this makes 96 bytes of user area. |
| 104–111 | Reserved. |
| 112–113, 114–119 | Bank locks and six one-time-programmable bytes. Confirm polarity and protection boundaries. |

The **120-byte** unit is separate from the reader. Contrast one-byte
erase/write with non-erasing bit setting. [K] wraps invalid addresses
and accepts writes even to nominally protected ranges. [H] disputes
that model. Do not use the emulator's permissiveness as evidence of a
successful physical write. Verify read-back, lock enforcement, interrupted
writes and ID handling with sacrificial test units (Q8).

**Player interaction** (`datasheet` [M] PDF pp. 8, 13, [L]).
At the prompt the player brings the illustrated side down within a
quarter inch of the lit centre. The manual describes five seconds and
sound confirmation. Modification cards can follow a character and a
later rescan saves progress. The game owns the prompt and timeout.
Offer a shelf of imported cards, **Place** and **Remove**, with the
current unit, write activity and detached-save warning visible. Leave
the unit present until removal. A replacement has a field-absent
interval, visible to firmware. No automatic success, title-selected
card, timed auto-eject or live host NFC input. [Plan §4](plan.md#4-card-persistence-and-movies)
defines the deterministic proposal.

### Two wired controllers

[M] PDF pp. 5–7 and K4429 p. 2 specify the main left DIN socket and
optional right pad, Start, Select, red, green, blue, yellow, left/right
shoulders and left/right triggers. Connect with power off. Direction
legends describe a **stick**. [B] controller sheet shows joystick inputs,
an ADC and an SPC11122A MCU. [Y] identifies the ADC as W55AD808 and
the six leads as ground, data, clock, enable, reset and 3.3 V.
There is evidence for analogue X/Y and digital buttons, none here for
a separate digital D-pad. A host D-pad may supply deterministic axis
extremes (`multi-source` for layout, `single-source` for pin order).

- The I²C master at `8813_0020–0038` has command, interrupt, divider,
  slave ID, port address, transmit and receive words [R] pp. 207–209.
  [Y][D] use the port address high nibble for pad 0/1 and low nibble
  for the requested sample. This is separate from the wire slave ID.
- [Y] returns active-high Blue, Start, Select, left/right shoulder and
  left/right trigger in bits 0–6 of sample 0, then Yellow, Red, Green
  in bits 5–7 of sample 1. Samples 2 and 3 give Y then X. [A] places
  neutral at 127 with up/left increasing. The check word is four times
  the sum of those four latched bytes plus the port index. Test a
  button change between reads.
- [Y] schedules 38 or 47 serial clocks for single 8- or 16-bit reads,
  at 27 MHz divided by four times (divider + 1). [F] reports a
  completion flag even with IRQ disabled and warns of fast responses.
  MCU latching, ACK, disconnected levels and axis calibration need Q9.
  This is `single-source` protocol evidence, not an MCU dump.

## 6. Software census

Five commercial games [L][W][X][A]. The seven SHA-1 values below
are **MAME disk identities** [X] (`single-source`). They are not raw
BIN, ISO, executable or TopEmu content digests. US package labels come
from [A]. The last column proposes checkpoints informed by [A][F].
Their runs include high-level services and synthetic cards. None
establishes TopEmu compatibility.

| Title | US edition | Disk SHA-1 | Checkpoint |
|---|---|---|---|
| X-Men (pack-in) | USE | `d2316c228c42474b429b8b8078f517022c850188` | Reach the menu from power-on. |
| X-Men | USE2 | Reported by [A] only, identity unverified | Scan a fighter, play a quick fight and rescan for progress. |
| Ben 10 (K4431) | USE1 | `b9ca64097a69d40c10f4b6412396ec06fcf8179b` | Observe loading and HVGA alignment. |
| Ben 10 | USE2 | `fa34cf65d91251cead457acbb1aa0cb51a26daff` | Move and attack in the first mission. |
| Interstellar Wrestling League (K4430) | USE1 | `ed2751a003d2b1f05153ede4557d6179b20c9444` | Follow the secondary load and line polling. |
| Interstellar Wrestling League | USE2 | `eb61153a60c2df4f08496b072e0ef5df6b181aa6` | Replace a character with a modifier during a bout. |
| Marvel Heroes | USE2 | `df8094339255ca9c2e44004177fb8cc3737beb2e` | Reach combat, save and reread the same card. |
| Spider-Man | USE1 [X], USA [A] | `41e9419601963883eb12e723e9f7184e983d09af` | Reach the first delivery prompt and exercise web swinging. |

[X] assigns 2006 to all seven entries. [F] dates the Spider-Man
volume to January 2007. Preserve that discrepancy, with no inference
from volume date to street date. [L] announces three launch titles
and a later Marvel Heroes release. [W] lists **Avatar: The Last
Air Bender** and **Nick Extreme Sports** as cancelled (`single-source`).
No identifiable prototype build, distinct non-US pressing or PAL
firmware was found in the Mattel listings, [X], [A], [F] or [W].
A cancellation, bundle or a PAL encoder mode earns no extra release
row. Direct Redump confirmation is outstanding (Q10).

**Card catalogue caveat.** Counting [K]'s software entries gives
85 Ben 10, 111 IWL, 70 Marvel Heroes, 60 Spider-Man and 119 X-Men.
All 445 have the bad-dump flag. The list explicitly describes these as
hand-generated and even includes unreleased designs. These are research
labels, never evidence of shipped quantities, genuine UIDs, authentic
initial saves or test images.

**Development routes.** [S] documents Hello World, PONG, controller,
CD and USB examples and a DOOM port. Separate stock-disc applications
from custom firmware and USB loaders. [H] describes an experimental
Little Big Adventure port with a compact card-save design tested in
emulation. [W] also reports CD-door, wireframe and Bluescale demos.
For the name `hyperscan-sdk` the concrete leads found were
`HyperScan-SPG29x-SDK`, `score-sdk` and `hstoolchain` [S][U].
The historical GCC port exposes SCORE7 and SCORE7D separately and
both byte orders [U]. Pin a toolchain and verify little-endian SCORE7
output on authored probes before trusting it. No build was attempted.

## 7. Physical questions

Each row is `unverified`. M0 should split independent questions into
individual ledger files after allocation. Capture board and part labels,
firmware/media hashes, probe revision, clock basis and first differing
event. Keep media and raw captures outside the repository.

| ID | What would resolve it |
|---|---|
| Q1 | Execute both asymmetric P-bit pairs under both T values. Record selected effects, exception PC, halfword branch, interrupt between compacts and dependent-operation latency. |
| Q2 | Read chip markings and check SDRAM width, mirrors and SRAM/local-store overlap. Compare cached/uncached CPU and DMA writes before and after maintenance. |
| Q3 | Measure strap and PLL transitions, refresh and contested grants. Timestamp simultaneous IRQs, timer reload, divisor zero, watchdog reset and RTC retention without mains power. |
| Q4 | Observe U1 selection from reset, internal-ROM access, NOR size and aliases, firmware revisions, service entry points and no-disc/test-menu behaviour on marked boards. |
| Q5 | Compare ISO-only and dual-descriptor test discs, TOC, speed/seek, DSP upload, sector tails, count-to-IRQ, lid, retries, audio and bad-media behaviour. |
| Q6 | Record field sync, parity and visible lines alongside PPU busy/IRQ and alternating coloured buffers. Resolve the MIU register conflict, tie order, blend rounding and HVGA origin. |
| Q7 | Feed synthetic impulses, loops, compressed blocks and image patterns. Measure DAC rate, FIFO/DMA boundaries, SPU mix, codec output and completion vector. |
| Q8 | Identify tag and reader revisions, framing, UID length, timings, locks, multiple tags, removal during programming and per-title persistence. |
| Q9 | Trace both controller sockets at rest, diagonals and extremes, with overlapping buttons and one absent pad. Check enable/reset, ACK, sample order and check word. |
| Q10 | Match product codes, ring markings, TOCs, firmware and independent hashes to revisions, territories, prototypes and card series. |

## 8. References

The proposed comparison order is vendor documentation for the named
part, board drawings for routing, then MAME for implemented behaviour.
Use the other reports below for missing functions and disagreements.
This is a proposal for review under the clean-room policy. Flick
explicitly derives several devices from MAME. Agreement with those
devices counts once. Licences describe provenance only.

### Manuals and drawings

The [Sunplus documents](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7)
and [board documents](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd/documentation/hyperscan)
are cited at the same archive revision. Manufacturer copyrights apply.
No redistribution licence is assumed. Use PDF page numbers, since
later chapters in [R] have older running headers.

- **[R]** Sunplus, *SPG290 Register Guide* v1.0, 15 Dec 2005,
  `SPG290A_REGISTER_GUIDE_V1.0.pdf`, pp. 24–25, 32–55, 61–170,
  186–195, 207–210, 274–280, 288–293, 317–346.
- **[P]** Sunplus, preliminary *SPG290A 32-bit Video Console* v0.1,
  6 Oct 2004, `SPG290A_DATASHEET_V0.1.pdf` p. 2.
- **[G]** Sunplus, *SPG290 Programming Guide* v0.5, Oct 2005,
  `SPG290_PROGRAMMING_GUIDE_V0.5.pdf` pp. 20–22.
- **[C]** Sunplus, *S+core 7 Processor Core Technical Reference Manual*
  (Fixed-MMU) v1.0, 22 Feb 2005, `SCORE_TECH_REF_MANUAL_V1.0.pdf`,
  pp. 11–48, 70–73, 99–126.
- **[I]** Sunplus, *S+core7 Programming Guide* v1.0, 5 July 2005,
  `SCORE_PROGRAMMING_GUIDE_V1.0.pdf` pp. 5–6.
- **[B]** `schematics/hyperscan-schematics-{1,2,3}-of-3.pdf`.
  Main board, 25 July 2006, sheets 2–3 and 5–7. Early Light Industrial,
  controller, sheet 1. Innovision, *Maitai SMT Reader*, F2021-1115
  issue 01, 9 June 2006, sheet 1.
- **[J]** *SPG290 CD Development Guide* v1.0, 27 Feb 2006,
  `CD Development Guide.doc`, sections 3.1–3.3 and 4.1–4.6.
- **[M]** Mattel, [K4386 instructions](https://service.mattel.com/instruction_sheets/k4386-0920.pdf),
  PDF pp. 3–8, 13, [K4429 controller](https://service.mattel.com/instruction_sheets/K4429-0920.pdf)
  p. 2 and [product directory](https://service.mattel.com/us/results.aspx?Ntt=hyperscan).
  Copyright Mattel.
- **[L]** Mattel, [launch announcement](https://www.gamesindustry.biz/industry-first-hybrid-video-gaming-system-launches-for-tweens),
  21 July 2006, carried by GamesIndustry.biz. Marketing and bundle
  information, no reuse assumed.
- **[N]** NFC Forum public [Type 1](https://nfc-forum.org/build/specifications/type-1-tag-specification/)
  and [Type 5](https://nfc-forum.org/build/specifications/type-5-tag-specification/)
  summaries. Technology classes only. Copyright NFC Forum.

### Implementations and catalogues

[MAME](https://github.com/mamedev/mame/tree/72764c31cd48f12e82bc86fbd8f92a33972a5dbd),
Sandro Ronco and contributors. Cited source files carry BSD-3-Clause,
software lists CC0-1.0. Paths share this pin.

- **[D]** `src/mame/tvgames/spg29x.cpp:5–68,189–326,339–359,376–390,435–499,554–559,625`.
  The HyperScan driver is marked nonworking and silent.
- **[E]** `src/devices/cpu/score/score.cpp:8–13,63,121–135,175–211,320–355`.
- **[V]** `src/devices/machine/spg290_ppu.cpp:35–43,166–174,279–327,395–421,475–560`.
- **[T]** `src/devices/machine/spg290_timer.cpp:51–153`.
- **[CD]** `src/devices/machine/spg290_cdservo.cpp:97–142,145–231,249–334,350–415`.
- **[Y]** `src/mame/tvgames/hyperscan_ctrl.cpp:5–20,37–59,91–106`
  and `src/devices/machine/spg290_i2c.cpp:52–67,95–137`.
- **[K]** `src/mame/tvgames/hyperscan_card.cpp:64–89,93–282`
  and `hash/hyperscan_card.xml:6–26,27–5488`.
- **[X]** `hash/hyperscan.xml:7–86`.

Other reports are `single-source` unless corroborated as indicated above.

- **[S]** ppcasm, [score-sdk](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd),
  `README.md:88–135,165–167`, `documentation/hyperscan/README.md:45–120,138–176,194–196`,
  `examples/hyperscan/all/helloworld/hyperscan_Prog.ld:1–21,76–88`.
  [HyperScan-SPG29x-SDK](https://github.com/ppcasm/HyperScan-SPG29x-SDK/tree/f84a338d0bdfec02201361c06cd0666b503ab4b3),
  `README.md:39,99–101`. No precise blanket licence identified.
- **[U]** Free Software Foundation, [GCC 4.9.4](https://github.com/gcc-mirror/gcc/blob/releases/gcc-4.9.4/gcc/config/score/score.opt),
  `gcc/config/score/score.opt:1–57` (GPL-3.0-or-later).
  [hstoolchain](https://github.com/hyperscandeveloper/hstoolchain/tree/9862425cb41c538d7f796b138f12e0374a01e0bb),
  `README.md:1–32`, licence unverified.
- **[A]** AloysHF, [HyperScanEmu](https://github.com/AloysHF/HyperScanEmu/tree/107eec31cd4abd5b24dac30bc9b8387755fdff90),
  BSD-3-Clause. `docs/Hardware.md:7–145`, `docs/Game-File-Formats.md:6–73`,
  `docs/Game-Compatibility.md:7–62,82–112`. Separate the HLE gameplay
  claims from the firmware boot tests.
- **[F]** Samuele Voltan, [Flick](https://github.com/vs-sr-dev/flick/tree/6e357336fb2c4ab1ab62abad62b3114466bf0393),
  `README.md:8–22,63–76,111–174,229–245`, `RECON.md:3–16,47–55,96–110,131–152,197–222,324–329`.
  MIT with BSD-3-Clause MAME-derived portions. Instrumented emulator
  observations include a repackaged X-Men disc.
- **[H]** vs-sr-dev, [hs-lba](https://github.com/vs-sr-dev/hs-lba/tree/9e7409a1072bced9375f64d597dd015079fbd0f1),
  `docs/RFID-SAVES.md:16–69,92–109,287–304`, GPL v2 licence file.
- **[W]** [HyperScan, software and retail sections](https://en.wikipedia.org/w/index.php?title=HyperScan&oldid=1391468327),
  Wikipedia contributors, CC BY-SA 4.0. Secondary leads only.
- **[O]** TopEmu at `dafd5a566`, `crates/top-disc/src/lib.rs:7–26,52–66`
  and `crates/top-disc/src/iso9660.rs:14–41,114–165`, MPL-2.0.
