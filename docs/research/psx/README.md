<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sony PlayStation: hardware research

- **Date:** 2026-12-23
- **Slug:** `psx`. Unknown range: U-4500..U-4599.
- **Status:** research note. The plan is in [plan.md](plan.md).
- **Scope:** the first PlayStation as a console: SCPH-1000 to SCPH-9000 series
  and the PSone (SCPH-100 series), all three regions. Development stations,
  the arcade boards built on the same chipset and the PocketStation as a
  stand-alone handheld are out of scope.

**Provenance.** This note uses documentation only: the PlayStation
specification maintained as `psx-spx` \[1], the MIPS R3000 family manuals
\[2]\[3]\[4], component datasheets \[5]\[6], service manuals \[7] and the public
documentation of test suites and emulators. Its author opened no emulator
source, no vendor source and no firmware disassembly. Every claim carries a
confidence label:

- `official`: a manufacturer document says it.
- `doc (psx-spx)`: the community specification says it. It is a
  reverse-engineering write-up with hardware tests behind most of it; where it
  marks its own doubt, this note repeats the doubt.
- `inferred`: follows from the cited facts by arithmetic shown here.
- `open`: not settled; an unknown file is planned for it.

## 1. Hardware inventory

### 1.1 Processor

| Item | Value | Confidence |
|---|---|---|
| Package | Sony CXD8530BQ / CXD8530CQ (early boards), CXD8606Q / AQ / BQ / CQ (later boards) | doc (psx-spx, pinouts) \[1] |
| Core | LSI Logic CoreWare CW33300 (LR33300 family), compatible with the MIPS R3000A instruction set (MIPS I), little-endian | doc (psx-spx) \[1], official for the instruction set \[2]\[4] |
| Clock | 33.8688 MHz = 44,100 Hz × 768, from a 67.7376 MHz oscillator halved | doc (psx-spx) \[1] |
| Floating point | none: coprocessor 1 is unusable and raises the coprocessor-unusable exception | doc (psx-spx) \[1] |
| Memory management | none: no TLB, the four TLB instructions raise reserved instruction; fixed KUSEG / KSEG0 / KSEG1 / KSEG2 mapping | doc (psx-spx) \[1] |
| Instruction cache | 4 KiB, direct-mapped, 256 lines of 4 words, tag = physical bits 31..12 plus 4 valid bits; KSEG1 fetches bypass it | doc (psx-spx) \[1] |
| Data cache | none. A 1 KiB "scratchpad" RAM sits at `0x1F80_0000` in its place | doc (psx-spx) \[1] |
| Coprocessor 0 | BPC (r3), BDA (r5), TAR (r6), DCIC (r7), BadVaddr (r8), BDAM (r9), BPCM (r11), SR (r12), CAUSE (r13), EPC (r14), PRID (r15, reads `0x0000_0002` on CXD8606CQ); r0–r2, r4, r10 raise reserved instruction | doc (psx-spx) \[1] |
| Coprocessor 2 | the Geometry Transformation Engine (GTE), inside the same package | doc (psx-spx) \[1] |
| Exception vectors | reset `0xBFC0_0000`; general `0x8000_0080` (BEV=0) or `0xBFC0_0180` (BEV=1); debug break `0x8000_0040` / `0xBFC0_0140` | official \[2], doc (psx-spx) \[1] |
| Exception codes in use | 0 Int, 4 AdEL, 5 AdES, 6 IBE, 7 DBE, 8 Sys, 9 Bp, 10 RI, 11 CpU, 12 Ov | official \[2] |

Behaviour an emulator must reproduce, all `official` for the R3000 family
\[2]\[4] and confirmed for this console by \[1]:

1. **Branch delay slot.** The instruction after a branch or jump always runs.
   An exception in the slot sets CAUSE.BD and EPC points at the branch.
2. **Load delay slot.** A loaded value is not visible to the instruction that
   follows the load. A second load to the same register in the slot cancels
   the first. `LWL` / `LWR` merge with the value still in flight.
3. **Cache isolation.** With SR.IsC set, data stores go to the instruction
   cache instead of memory; the firmware uses this to flush the cache. The
   cache control register at `0xFFFE_0130` selects tag-test mode and enables.
4. **Bus errors.** Unmapped addresses raise IBE / DBE; unaligned accesses raise
   AdEL / AdES with BadVaddr set.
5. **Interrupts.** One external line (CAUSE.IP2) carries the OR of
   `I_STAT & I_MASK`. Software interrupts are CAUSE bits 8 and 9. The
   three-deep KU/IE stack in SR is pushed on exception and popped by `RFE`.
6. **Multiply and divide timing** depends on operand magnitude (multiply 6, 9
   or 13 cycles; divide 36). `doc (psx-spx)`.
7. **Instruction timing.** The CPU is pipelined: nominally one cycle per
   instruction plus bus waits set by the memory-control registers, plus
   cache-miss refill from RAM or ROM. Exact wait counts per region are only
   partly documented (`open`, U-4501).

### 1.2 Geometry Transformation Engine

Fixed-point vector and matrix unit reached through coprocessor-2 instructions
(`MFC2`, `CFC2`, `MTC2`, `CTC2`, `LWC2`, `SWC2` and `COP2 imm25`). 32 data
registers (vectors V0–V2, colour, OTZ, IR0–IR3, screen XY and Z FIFOs, colour
FIFO, MAC0–MAC3, IRGB / ORGB, LZCS / LZCR) and 32 control registers (rotation,
light and colour matrices, translation, background and far colour, screen
offset, projection distance H, depth-cue coefficients, Z scale factors and
FLAG). `doc (psx-spx)` \[1].

| Opcode (bits 5..0) | Command | Cycles | | Opcode | Command | Cycles |
|---|---|---:|---|---|---|---:|
| `0x01` | RTPS | 15 | | `0x1E` | NCS | 14 |
| `0x06` | NCLIP | 8 | | `0x20` | NCT | 30 |
| `0x0C` | OP | 6 | | `0x28` | SQR | 5 |
| `0x10` | DPCS | 8 | | `0x29` | DCPL | 8 |
| `0x11` | INTPL | 8 | | `0x2A` | DPCT | 17 |
| `0x12` | MVMVA | 8 | | `0x2D` | AVSZ3 | 5 |
| `0x13` | NCDS | 19 | | `0x2E` | AVSZ4 | 6 |
| `0x14` | CDP | 13 | | `0x30` | RTPT | 23 |
| `0x16` | NCDT | 44 | | `0x3D` | GPF | 5 |
| `0x1B` | NCCS | 17 | | `0x3E` | GPL | 5 |
| `0x1C` | CC | 11 | | `0x3F` | NCCT | 39 |

Exactness rules that titles depend on (`doc (psx-spx)`): 44-bit accumulator
overflow flags per MAC, saturation of IR1–IR3 with the `lm` bit choosing the
lower bound, the special IR3 saturation flag rule of RTPS / RTPT, the
unsigned Newton-Raphson division with its 257-entry reciprocal table and the
`0x1FFFF` clamp, the colour FIFO saturation, the readback forms of IRGB / ORGB
and LZCR, the sign-extension rules on register read, and FLAG bit 31 as the OR
of bits 30..23 and 18..13. Unused opcodes and the behaviour of the MVMVA
"far colour" translation selector with its known bug are documented as
observed and go into the specification as such.

### 1.3 Graphics

| Item | Value | Confidence |
|---|---|---|
| Chip | Sony CXD8514Q (160 pins, early boards) and CXD8561Q / BQ / CQ (208 pins, later boards) | doc (psx-spx, pinouts) \[1] |
| Video RAM | 1 MiB seen by software: 1024 × 512 cells of 16 bits. Dual-port VRAM on early boards, 2 MiB SGRAM (half used) on later ones | doc (psx-spx) \[1] |
| Ports | `0x1F80_1810` GP0 (write) / GPUREAD (read); `0x1F80_1814` GP1 (write) / GPUSTAT (read) | doc (psx-spx) \[1] |
| Primitives | 3- and 4-vertex polygons (flat or Gouraud, raw or textured, opaque or semi-transparent), lines and polylines, rectangles (free size, 1×1, 8×8, 16×16), fill, VRAM-to-VRAM copy, CPU-to-VRAM and VRAM-to-CPU transfers | doc (psx-spx) \[1] |
| Textures | 4-bit and 8-bit with a colour table, 15-bit direct; 256 × 256 texture pages; texture window (mask and offset in steps of 8) | doc (psx-spx) \[1] |
| Blending | four modes: B/2 + F/2, B + F, B − F, B + F/4 | doc (psx-spx) \[1] |
| Dither | 4 × 4 signed matrix applied before 8-to-5-bit truncation, on Gouraud and modulated textured polygons and on lines | doc (psx-spx) \[1] |
| Mask bit | bit 15 of each cell: "set on draw" and "skip cells whose bit is set" | doc (psx-spx) \[1] |
| Command FIFO | 16 words | doc (psx-spx) \[1] |
| Display | 256, 320, 368, 512 or 640 dots wide; 240 lines progressive or 480 interlaced; 15-bit or 24-bit display read-out; display area start, horizontal and vertical ranges set through GP1 | doc (psx-spx) \[1] |
| Geometry limits | 11-bit signed vertex coordinates plus the drawing offset; a polygon wider than 1023 or taller than 511 is dropped; no sub-pixel precision, no perspective correction, no depth buffer | doc (psx-spx) \[1] |

The rasteriser draws with integer edge walking and fixed fill rules (the
right and bottom edges are not drawn). Texture coordinates and colours are
interpolated with fixed precision. The two chip generations differ in
documented ways \[1] (`doc (psx-spx)`, "GPU versions"):

- modulated textures: the early chip computes `((colour / 8) × texel) / 2`,
  the later one `(colour × texel) / 16`;
- the later chip adds horizontal and vertical flip for textured rectangles
  and answers the version query of GP1 `0x10` with 2;
- the early chip addresses 1 MiB of dual-port VRAM, the later one 2 MiB of
  ordinary RAM of which software reaches 1 MiB;
- the early chip's fill command misbehaves for some horizontal positions.

The specification lists no difference in texture window, dithering or mask
bit. The generation is therefore a property of the console profile (U-4522
keeps the list open).

Drawing takes time on the real chip, and software can see it through the
"ready" bits of GPUSTAT and through DMA completion. The cost per primitive is
not documented with certainty (`open`, U-4521).

### 1.4 Video timing and the clock tree

Two independent oscillators on most boards \[1] (`doc (psx-spx)`, pinouts):

| Clock | Exact value | Notes |
|---|---|---|
| CPU oscillator | 67,737,600 Hz nominal | ÷2 = 33,868,800 Hz system clock; ÷1536 = 44,100 Hz |
| System clock | 33,868,800 Hz = 44,100 × 768 | CPU, timers, DMA, serial ports, MDEC |
| Sound sample clock | 44,100 Hz = system clock ÷ 768 | SPU output; reverb at 22,050 Hz |
| CD signal processor | 16,934,400 Hz = system clock ÷ 2 | 75 sectors per second at single speed: one sector = 451,584 system clocks (`inferred`: 33,868,800 ÷ 75) |
| Video oscillator, NTSC boards | 53,693,175 Hz nominal (15 × the 3,579,545 Hz colour subcarrier) | the colour standard's exact subcarrier is 315/88 MHz, which gives 53,693,181.8 Hz; the difference is far below crystal tolerance |
| Video oscillator, PAL boards | 53,203,425 Hz (12 × 4,433,618.75 Hz) | |
| Video clock, PSone PAL board | system clock × 11/7 = 53,222,400 Hz | one oscillator and a multiplier; only this board has an exact ratio to the CPU clock |

Dot clock = video clock ÷ 10, 8, 7, 5 or 4 for the 256, 320, 368, 512 and
640-dot modes. `doc (psx-spx)`.

Lines per frame: 263 (NTSC progressive), 262.5 (NTSC interlaced), 314 (PAL
progressive), 312.5 (PAL interlaced). `doc (psx-spx)`.

Video clocks per line. The specification gives two figures that disagree:

- its older notes say 3413 (NTSC) and 3406 (PAL), each with a question mark;
- its nominal refresh rates (59.940 / 59.826 Hz NTSC, 50.000 / 49.761 Hz PAL)
  imply 3412.5 and 3405 (`inferred`: 53,693,175 ÷ 15,734.27 and
  53,203,425 ÷ 15,625).

The second pair matches the television standards exactly (227.5 subcarrier
cycles × 15, and 283.75 × 12 rounded), so it is the more likely hardware
value, with the half cycle either alternating between lines or absorbed in
the horizontal counter. This is `open` (U-4520). The plan picks 3412.5 / 3405
as the model and records the alternative.

On boards with two oscillators the video clock is not locked to the CPU
clock. A deterministic emulator must still fix the ratio: the plan models
each as an exact rational on one common tick grid (decision D4).

Timer sources: timer 0 counts the system clock or the dot clock; timer 1 the
system clock or horizontal blanking; timer 2 the system clock or the system
clock ÷ 8. Timers 0 and 1 can also be gated or reset by horizontal and
vertical blanking. `doc (psx-spx)`.

### 1.5 Sound

| Item | Value | Confidence |
|---|---|---|
| Chip | a Sony sound chip on early boards, merged with the CD signal processor into one chip on late boards; the part numbers are in the pinout pages of \[1] and go into the module header when it is written | doc (psx-spx, pinouts) \[1] |
| Registers | `0x1F80_1C00`..`0x1F80_1FFF` (the range from `0x1F80_1E80` is unused) | doc (psx-spx) \[1] |
| Sound RAM | 512 KiB; the first 4 KiB receive four capture buffers (CD left, CD right, voice 1, voice 3) | doc (psx-spx) \[1] |
| Voices | 24, each an ADPCM stream: 16-byte blocks = 2 header bytes + 28 samples of 4 bits, 5 prediction filters, loop start / loop end / repeat flags | doc (psx-spx) \[1] |
| Pitch | 14-bit step in 4.12 fixed point, clamped to 4× (176,400 Hz); optional modulation by the previous voice's output | doc (psx-spx) \[1] |
| Interpolation | 4-tap Gaussian from a 512-entry table | doc (psx-spx) \[1] |
| Envelope | attack (linear or exponential), decay, sustain (level and direction, linear or exponential), release; per-channel volume with optional sweep | doc (psx-spx) \[1] |
| Noise | one shared generator with shift and step fields; per-voice noise select | doc (psx-spx) \[1] |
| Reverb | one stereo unit at 22,050 Hz: same-side and cross reflections, four comb filters, two all-pass filters, 39-tap FIR for the rate change; its work area is the top of sound RAM from a programmable base | doc (psx-spx) \[1] |
| Inputs | CD audio (CD-DA or decoded XA) and an external input (expansion port), each with volume and reverb send | doc (psx-spx) \[1] |
| Interrupt | raised when the address being read or written in sound RAM equals the IRQ address register (interrupt 9) | doc (psx-spx) \[1] |
| Transfer | manual writes through a FIFO, or DMA channel 4, in either direction | doc (psx-spx) \[1] |

### 1.6 Motion decoder (MDEC)

Inside the CPU package. `0x1F80_1820` takes commands and parameters and
returns data; `0x1F80_1824` is control and status. Three commands: decode
macroblocks (output depth 4, 8, 15 or 24 bits), set the two 64-entry
quantisation tables, set the 64-entry scale table. Input is run-length coded
8 × 8 blocks in the order Cr, Cb, Y1..Y4; output is 16 × 16 colour macroblocks
(or 8 × 8 monochrome). DMA channel 0 feeds it and channel 1 drains it.
`doc (psx-spx)` \[1]. The arithmetic of the inverse transform is documented to
the bit; the decode time per block is not (`open`, U-4560).

### 1.7 CD-ROM subsystem

| Part | Role | Confidence |
|---|---|---|
| Sub-CPU (Motorola 68HC05 family, mask ROM, several versions) | runs the drive: servo, seek, the command protocol, the licence check | doc (psx-spx) \[1] |
| CD-ROM decoder (CXD1199BQ on early boards, CXD1815Q later) | sector sync, descrambling, error correction, the host interface FIFOs, XA-ADPCM decoding | official for the CXD1199 \[6], doc (psx-spx) \[1] |
| Signal processor (CXD2510Q, CXD2545Q, later CXD2938Q) | EFM, CIRC, subcode, digital audio out | official \[5], doc (psx-spx) \[1] |

Host interface: four byte registers at `0x1F80_1800`..`0x1F80_1803`, banked by
a two-bit index. They expose a command register, a 16-byte parameter FIFO, a
16-byte response FIFO, the sector data buffer (also drained by DMA channel 3),
interrupt enable and flags, the CD-audio volume matrix and the XA mute
control. `doc (psx-spx)`.

Interrupt codes: INT1 data ready, INT2 command complete, INT3 acknowledge,
INT4 end of data, INT5 error. `doc (psx-spx)`.

Commands (`doc (psx-spx)`): Sync `00`, GetStat `01`, SetLoc `02`, Play `03`,
Forward `04`, Backward `05`, ReadN `06`, MotorOn `07`, Stop `08`, Pause `09`,
Init `0A`, Mute `0B`, Demute `0C`, SetFilter `0D`, SetMode `0E`, GetParam
`0F`, GetLocL `10`, GetLocP `11`, SetSession `12`, GetTN `13`, GetTD `14`,
SeekL `15`, SeekP `16`, Test `19` (with sub-functions), GetID `1A`, ReadS
`1B`, Reset `1C`, GetQ `1D`, ReadTOC `1E`, and the unlock sequence `50`..`57`.

Timing figures from \[1], measured in system clocks on a PAL PSone
(average; the specification also gives a range):

| Event | System clocks |
|---|---:|
| Command to INT3, drive spinning | `0x000C4E1` (range `0x0004A73`..`0x003115B`) |
| Command to INT3, motor stopped | `0x0005CF4` |
| Init, first response | `0x0013CCE` |
| GetID, second response | `0x0004A00` |
| Pause, second response | `0x021181C` at single speed, `0x010BD93` at double speed, `0x0001DF2` if already paused |
| Stop, second response | `0x0D38ACA` at single speed, `0x18A6076` at double speed, `0x0001D7B` if already stopped |
| Reset | further commands refused for about `0x400000` |
| Sector period | 451,584 at single speed, 225,792 at double speed (`inferred`) |
| Seek | "still unknown" in the specification (`open`, U-4540) |

Disc format: CD-ROM XA. Data files are Mode 2 Form 1 (2048 bytes), streamed
audio and video are Mode 2 Form 2 (2324 bytes) with a subheader (file,
channel, submode, coding). XA-ADPCM is 37,800 or 18,900 Hz, 4 or 8 bits, mono
or stereo, 18 sound groups per sector, resampled to 44,100 Hz by a documented
filter. CD-DA tracks play through the same path. `doc (psx-spx)`.

Copy protection, three layers:

1. **Licence string in the lead-in wobble.** The sub-CPU reads a region
   string ("SCEI", "SCEA" or "SCEE") that is modulated on the wobble of the
   lead-in and is not part of the data. A disc image cannot carry it. GetID
   reports the result. `doc (psx-spx)`. Decision D9 in the plan says how the
   emulated drive decides.
2. **Region lock in firmware.** The console firmware checks the licence text
   in the disc's system area against its own region. This is plain guest
   code and needs nothing special.
3. **Subchannel checks.** A set of European releases stores key bits by
   corrupting the Q subchannel of chosen sectors, and reads them back with
   GetLocP / GetQ. Other releases test for drive modifications by timing or by
   sending commands the modified hardware answers differently. The first
   kind needs the disc's real subchannel; the second needs correct command
   behaviour. `doc (psx-spx)`, Redump documentation \[10].

Multi-disc titles ask for a disc change while running: the lid sensor
(status bit "shell open") must be modelled, and the host needs a disc-swap
action with a minimum open time.

### 1.8 DMA, interrupts and timers

- **DMA.** Seven channels: 0 MDEC in, 1 MDEC out, 2 GPU, 3 CD-ROM, 4 SPU,
  5 expansion port, 6 ordering-table clear. Registers at
  `0x1F80_1080 + 0x10 × n` (base address, block control, channel control),
  the priority and enable register at `0x1F80_10F0` and the interrupt
  register at `0x1F80_10F4`. Three transfer modes (all at once, block by
  block on device request, linked list for the GPU), optional chopping that
  yields the bus back to the CPU. Channel 6 writes a reverse-linked list
  without any device. `doc (psx-spx)`.
- **Interrupts.** `I_STAT` at `0x1F80_1070`, `I_MASK` at `0x1F80_1074`. Bits:
  0 vertical blank, 1 GPU, 2 CD-ROM, 3 DMA, 4–6 timers 0–2, 7 controller and
  memory card, 8 serial port, 9 SPU, 10 light pen / expansion. Requests latch
  on an edge and are cleared by writing zero. `doc (psx-spx)`.
- **Timers.** Three 16-bit counters at `0x1F80_1100 + 0x10 × n` (count, mode,
  target), with the sources of §1.4. `doc (psx-spx)`.

### 1.9 Memory map

| Physical address | Size | Contents |
|---|---:|---|
| `0x0000_0000` | 2 MiB | main RAM, mirrored through the first 8 MiB by default |
| `0x1F00_0000` | 8 MiB | expansion region 1 (parallel port) |
| `0x1F80_0000` | 1 KiB | scratchpad (not reachable through KSEG1) |
| `0x1F80_1000` | 4 KiB | I/O ports |
| `0x1F80_2000` | 8 KiB | expansion region 2 (debug serial chip, POST display) |
| `0x1FA0_0000` | 2 MiB | expansion region 3 |
| `0x1FC0_0000` | 512 KiB | firmware ROM |
| `0xFFFE_0130` | 4 bytes | cache control (KSEG2) |

KSEG0 (`0x8000_0000`) and KSEG1 (`0xA000_0000`) both map physical
`0x0000_0000`..`0x1FFF_FFFF`. Not on the CPU bus: 1 MiB video RAM, 512 KiB
sound RAM, 32 KiB CD sector buffer. I/O blocks: memory control
`0x1F80_1000`..`0x1F80_1023` and `0x1F80_1060`; controller port
`0x1F80_1040`..`0x1F80_104F`; serial port `0x1F80_1050`..`0x1F80_105F`;
interrupts `0x1F80_1070`; DMA `0x1F80_1080`; timers `0x1F80_1100`; CD-ROM
`0x1F80_1800`; GPU `0x1F80_1810`; MDEC `0x1F80_1820`; SPU `0x1F80_1C00`. All
`doc (psx-spx)` \[1].

### 1.10 Controller and memory card bus

A synchronous serial port (data, command, clock, select per slot, acknowledge)
at `0x1F80_1040` (data), `…44` (status), `…48` (mode), `…4A` (control), `…4E`
(baud reload). Default rate about 250 kbit/s, eight bits, least significant
first. The device pulls acknowledge after each byte except the last; the
acknowledge edge raises interrupt 7. `doc (psx-spx)`.

| Device | Identifier | Worth supporting |
|---|---|---|
| Digital pad | `0x5A41` | yes, first |
| Analog pad (two sticks, vibration), digital / analog / configuration modes | `0x5A41` / `0x5A73` / `0x5AF3` | yes, first; configuration commands `0x40`..`0x4F` |
| Analog joystick (flight stick) | `0x5A53` | later |
| Mouse | `0x5A12` | yes |
| Twist controller (neGcon) | `0x5A23` | yes |
| Light gun, video-timed type | `0x5A63` | yes: it needs the dot position of the beam |
| Light gun, serial type | `0x5A31` | later |
| Multitap (four pads and four cards per port) | `0x5A80` | yes |
| Paddle and other steering devices | several | later |
| Memory card | commands `0x52` read, `0x57` write, `0x53` identify | yes, first |
| PocketStation | memory card commands plus its own | card behaviour only |

Memory card: 128 KiB of flash = 16 blocks of 8 KiB = 1024 frames of 128
bytes. Block 0 holds the directory; 15 blocks hold files. Each transfer
carries an XOR checksum and a status flag that tells software the card was
changed. `doc (psx-spx)`.

### 1.11 Other ports

- **Serial port** (`0x1F80_1050`): a UART on the rear connector, used by
  link-cable titles. Removed on the PSone. `doc (psx-spx)`.
- **Parallel port** (expansion region 1): a ROM mapped here can hook the
  firmware before and after its start-up through two header entries. Used by
  cheat cartridges and development boards. Removed from the SCPH-9000 series.
  `doc (psx-spx)`.
- **Audio / video outputs**: composite, S-Video and RGB on every model;
  separate RCA jacks only on the first models.

### 1.12 Firmware

A 512 KiB ROM holding the kernel, the boot sequence and the shell (memory
card manager and CD player). It is required: the kernel services the
controllers, memory cards, events and file access that almost every title
calls. The owner rule "BIOS required, no HLE" applies as follows: the machine
always runs a ROM image on the emulated CPU, and no kernel call is ever
intercepted or replaced, in any execution profile.

Images are identified by SHA-1 only. All are 524,288 bytes. Hashes below are
the ones published in the Redump firmware datfile \[8] and repeated by the
libretro system-file database \[8]; versions follow the table in \[1]
("BIOS versions"). File names vary between collections, so only the hash
identifies an image.

| Version, date | Region | Models | SHA-1 |
|---|---|---|---|
| 1.0 | Japan | SCPH-1000 | `343883a7b555646da8cee54aadd2795b6e7dd070` |
| 1.1, 1995-01-22 | Japan | SCPH-3000 | `b06f4a861f74270be819aa2a07db8d0563a7cc4e` |
| 2.0, 1995-05-07 | North America | SCPH-1001 | `649895efd79d14790eabb362e94eb0622093dfb9` |
| 2.0, 1995-05-10 | Europe | SCPH-1002 | `20b98f3d80f11cbf5a7bfd0779b0e63760ecc62c` |
| 2.1, 1995-07-17 | Japan | SCPH-3500 | `e38466a4ba8005fba7e9e3c7b9efeba7205bee3f` |
| 2.1, 1995-07-17 | North America | SCPH-1001 | `ca7af30b50d9756cbd764640126c454cff658479` |
| 2.1, 1995-07-17 | Europe | SCPH-1002 | `76cf6b1b2a7c571a6ad07f2bac0db6cd8f71e2cc` |
| 2.2, 1995-12-04 | Japan | SCPH-5000 | `ffa7f9a7fb19d773a0c3985a541c8e5623d2c30d` |
| 2.2, 1995-12-04 | North America | SCPH-1001, SCPH-5003 | `10155d8d6e6e832d6ea66db9bc098321fb5e8ebf` |
| 2.2, 1995-12-04 | Europe | SCPH-1002 | `b6a11579caef3875504fcf3831b8e3922746df2c` |
| 3.0, 1996-09-09 | Japan | SCPH-5500 | `b05def971d8ec59f346f2d9ac21fb742e3eb6917` |
| 3.0, 1996-11-18 | North America | SCPH-5501, SCPH-5503, SCPH-7003 | `0555c6fae8906f3f09baf5988f00e55f88e9f30b` |
| 3.0, 1997-01-06 | Europe | SCPH-5502, SCPH-5552 | `f6bc2d1f5eb6593de7d089c425ac681d6fffd3f0` |
| 4.0, 1997-08-18 | Japan | SCPH-7000, SCPH-7500, SCPH-9000 | `77b10118d21ac7ffa9b35f9c4fd814da240eb3e9` |
| 4.1, 1997-12-16 | North America | SCPH-7001, SCPH-7501, SCPH-7503, SCPH-9001, SCPH-9003 | `14df4f6c1e367ce097c11deae21566b4fe5647a9` |
| 4.1, 1997-12-16 | Europe | SCPH-7002, SCPH-7502, SCPH-9002 | `8d5de56a79954f29e9006929ba3fed9b6a418c1d` |
| 4.3, 2000-03-11 | Japan | SCPH-100 | `339a48f4fcf63e10b5b867b8c93cfd40945faf6c` |
| 4.4, 2000-03-24 | North America | SCPH-101 | `7771d6e90980408f753891648685def6dd42ef6d` |
| 4.4, 2000-03-24 | Europe | SCPH-102 | `beb0ac693c0dc26daf5665b3314db81480fa5c7c` |
| 4.5, 2000-05-25 | North America | SCPH-101 | `dcffe16bd90a723499ad46c641424981338d8378` |
| 4.5, 2000-05-25 | Europe | SCPH-102 | `dbc7339e5d85827c095764fc077b41f78fd2ecae` |

The version 3.0 images (SCPH-5500, 5501, 5502) are the set that the Mednafen
and Beetle PSX documentation ask for, one per region \[14]\[15]. Versions
differ in ways software can see (CD-ROM and controller routines were fixed
over time, and the shell changed), so the profile records which image a
console model shipped with.

**Free replacement.** The PCSX-Redux project publishes "OpenBIOS" under the
MIT licence \[9]. It is firmware: a ROM image that runs on the emulated CPU,
so selecting it does not conflict with the owner rule. It is not a route to
high-level emulation and the plan does not treat it as one. What its own
documentation says:

- it does nearly everything the retail image does at start-up, and many
  titles start; a short list of titles is known not to work;
- the retail shell (logo, CD player, memory card manager) is not reproduced:
  a different, separate program takes its place;
- it was "rewritten based off the reverse engineering of a dump" of a retail
  image and reproduces retail defects on purpose.

Whether an MIT-licensed work with that origin can ship inside TopEmu is an
owner decision. Until then it is something the user may supply, by hash,
like any other image. The other known replacement, the built-in kernel of a closed-source emulator, cannot be
used at all.

### 1.13 Console models and regions

| Board | Models | What changed for an emulator |
|---|---|---|
| PU-7 | SCPH-1000 | early GPU, dual-port VRAM, first CD sub-CPU version; every port present |
| PU-8 | SCPH-1001 / 1002, 3000, 3500 | early boards keep the early chipset, late ones carry the later GPU and the second sub-CPU version |
| PU-18 | SCPH-5500 series | later GPU; third sub-CPU version |
| PU-20 | SCPH-7000 series | firmware 4.x |
| PU-22 | SCPH-7500 series | sound and CD chips merged; fourth sub-CPU version |
| PU-23 | SCPH-9000 series | parallel port removed |
| PM-41 | SCPH-100 series (PSone) | serial port removed; single oscillator on the PAL board; new shell |

The CD sub-CPU reports four version families through the test command, in
step with the boards above (1994, 1995, 1996–97, 1998–2001). The Video CD
model (PU-16) and the development units are out of scope (D1 of the plan).
`doc (psx-spx)` \[1], model list from \[11].

Regions: NTSC-J (models ending in 0), NTSC-U (1), PAL (2), and NTSC-J for Asia
(3). The region fixes the video oscillator, the firmware image, the licence
string the drive accepts and the default video standard. `doc (psx-spx)`,
PlayStation development wiki \[11].

### 1.14 Library

Approximate counts, for sizing only; none is used for a decision.

- Releases listed per region by the PSX DataCenter \[16]: about 1,410 in
  North America, 2,590 in Europe and 4,850 in Japan (list rows, so a title
  released in three regions counts three times).
- More than one disc: about 76, 204 and 461 of those rows.
- Subchannel protection: about 100 European titles \[1]; the Redump sidecar
  collection holds 233 disc files \[10].
- Peripheral support, from public lists: multitap about 330 titles, mouse
  about 170, twist controller 65, PocketStation 87, link cable 56, the
  video-timed light gun about 22. No count was found for the analog pad, which
  most releases from 1998 on support.

## 2. What TopEmu already has

| Crate | Reuse |
|---|---|
| `top-disc` | the disc contract: raw 2352-byte frames with 96 subcode bytes, sessions, tracks and indexes, sector evidence for protection, ISO 9660 discovery. The CUE and CHD importers in `top-content` feed it. |
| `top-state`, `top-state-derive` | snapshot encoding for every new chip |
| `top-time` | tick domains and rational accumulators for the two oscillators |
| `top-bus` | bus-cycle, observer and host-event types |
| `top-audio` | the deterministic mix to the canonical sample grid (44,100 Hz in, 48,000 Hz out) |
| `top-vectors` | the single-instruction vector rig, for a MIPS vector set |
| `top-cheats`, `top-achievements` | cheat patch engine and RetroAchievements service; both need a PlayStation memory description |
| `top-host-api`, `top-session`, `top-runtime`, `top-ui` | debugger extension points per family, session and desktop |
| `top-libretro-host` | hosting another core beside ours for side-by-side comparison |
| ADR-0044 draw list | the contract through which an enhanced renderer sees what the machine drew; the PlayStation GPU is its natural third user |

What the PlayStation needs beyond the current CD contract:

1. **XA sectors.** Mode 2 Form 1 / Form 2 classification, the subheader, and
   the Form 1 error correction that `top-disc` records as open (U-0210). The
   drive delivers raw sectors, so correction is only needed for diagnostics
   and for import verification.
2. **Subchannel from sidecar files.** The Q corruption of protected discs
   usually travels in a small sidecar (SBI or LSD format \[10]) next to a CUE
   image, or inside a CHD with subcode. The importer must merge a sidecar
   into the frames' subcode and mark it in the sector evidence.
3. **Lead-in facts.** The licence wobble is not in any image. The contract
   needs a place for "lead-in properties the image cannot carry", filled by
   the importer from the disc's identity.
4. **Disc sets.** Titles with several discs share memory-card saves and ask
   for a swap; the session needs a set of media and a lid action.

## 3. What is new

- CPU core: MIPS I (`top-r3000`), with the console's cache and coprocessor 0.
- GTE (`top-gte`), GPU (`top-psx-gpu`), SPU (`top-psx-spu`), MDEC
  (`top-mdec`), CD-ROM controller (`top-psx-cdc`), and the family crate
  (`top-psx`) with the bus, DMA, timers, interrupt controller, serial ports,
  controllers and memory cards.
- No existing TopEmu chip is reused inside the console: nothing in it is
  shared with an earlier family.

## 4. Test suites

| Suite | Licence | Covers |
|---|---|---|
| `ps1-tests` (JaCzekanski) \[12] | MIT | CD-ROM (disc swap, position), CPU (access time, code in I/O space, coprocessors), DMA (chain looping, chopping, ordering table), GPU (about 18 tests: mask bit, colour-table cache, version detect and others), GTE (fuzz and full run), MDEC, SPU, timers |
| SingleStepTests `r3000` \[17] | MIT | 1,000 cases per CPU and GTE instruction with load and branch delay state. Generated from one emulator's interpreter, not from hardware, so agreement with it is `single-source` |
| Amidog `psxtest` (CPU, complex CPU, GTE, GPU) \[18] | no licence stated | instruction semantics, GTE official and unofficial bits, all GPU primitives |
| `psx-hardware-tests` (simias) \[19] | no licence stated | load delay, instruction cache, interrupt register, GTE commands, GPU draw rule, MDEC quantisation, timer 1 on horizontal sync, CD-ROM version, controller acknowledge length |
| `PSX` by Peter Lemon \[13] | no licence file | CPU instruction groups, GTE, GPU, MDEC and SPU demonstrations |
| "PSX diag" published with the specification's author's tools \[20] | no licence stated | pixel-exact GPU render tests and corrected versions of the Amidog tests |

Third-party test programs are media: they are never committed, only named by
hash. Tests we write ourselves live in the repository as source.

## 5. Reference emulator candidates

Named from their documentation only.

| Emulator | Licence | Trusted for |
|---|---|---|
| Mednafen (`psx` module) | GPL-2.0 | long-standing accuracy baseline with a software renderer; command-line driven; last release 1.32.1; already this project's reference for two other systems |
| Beetle PSX (libretro) | GPL-2.0 | Mednafen's module as a libretro core, with extra speed options: same lineage, so one voice; runs under `top-libretro-host` |
| DuckStation | CC BY-NC-ND 4.0, some files PolyForm Strict (since September 2024; GPL-3.0 before) | very active, aims at playability and speed, ships cheat and patch databases; its licence forbids derived work: comparison reference; may be read, no code copied or transliterated, nothing bundled. Similarity-scan pin: [`c5a0ba99`](https://github.com/stenzek/duckstation/tree/c5a0ba997fe9c3f2e58bf057d2f027f81c1bac32) |
| PCSX-Redux | GPL-2.0 | development emulator with a debugger, a GDB server, Lua scripting and a command-line build; calls itself experimental |
| ares (`ps1` core) | ISC | accuracy-first project; the source of the SingleStepTests `r3000` set |
| MAME (`psx` driver) | GPL-2.0-or-later overall, most files BSD-3-Clause | scriptable (Lua, debugger); covers the arcade boards on the same chipset; its accuracy for the console was not verified here |
| XEBRA, no$psx | closed | black box only |
| Avocado, rustation-ng | GPL-2.0 (Avocado) | smaller projects with subchannel-protection support and a low-level CD controller; comparison voices at most |

Proposal for the reference row of the clean-room policy (decision D2):
**Mednafen `psx`** as the reference, then compare with PCSX-Redux, ares, MAME
and DuckStation (may be read; no code copied or transliterated; nothing
bundled).

## 6. Open questions

Each becomes an unknown file in U-4500..U-4599 when the code that depends on
it is written.

| Number | Question |
|---|---|
| U-4500 | Do CPU revisions differ in PRID and in the unimplemented COP0 registers? |
| U-4501 | Exact bus wait cycles per region and per access width; cost of an instruction-cache refill |
| U-4502 | Which unaligned and reserved encodings does the CPU decode as other instructions instead of raising reserved instruction? |
| U-4510 | GTE results for unused opcodes and for commands issued while one is in progress |
| U-4520 | Video clocks per line: 3413 / 3406 or 3412.5 / 3405, and how the half cycle is spent |
| U-4521 | Drawing time per primitive and the exact behaviour of the GPUSTAT ready bits |
| U-4522 | Full list of rounding differences between the early and the later GPU |
| U-4530 | SPU: exact reverb buffer addressing at the wrap, and the noise generator's timer |
| U-4540 | Seek time as a function of distance, speed and drive generation |
| U-4541 | Differences between sub-CPU versions that software can observe |
| U-4542 | Motor spin-up and speed-change settle times |
| U-4550 | Memory card and controller acknowledge timing, per device |
| U-4560 | MDEC decode time per block |
| U-4570 | Phase and drift between the two oscillators on boards that have both |

## References

1. `psx-spx`, the PlayStation specification (Martin Korth's "Nocash PSX
   Specifications", maintained by the community):
   <https://psx-spx.consoledev.net/>. Pages used: CPU specifications, memory
   map, I/O map, memory control, interrupts, DMA channels, timers, graphics
   processing unit, geometry transformation engine, sound processing unit,
   macroblock decoder, CD-ROM drive, controllers and memory cards, serial
   interfaces, expansion port, pinouts, kernel.
2. IDT, *R30xx Family Software Reference Manual*, 1994.
3. IDT, *R3051 / R3052 RISController Hardware User's Manual*, rev. 1.3, 1992.
4. LSI Logic, *CW33000 MIPS Embedded Processor User's Manual*, 1992 (nearest
   published core manual; the LR33300 / L64360 datasheets cited by \[1] were
   not found online).
5. Sony, *CXD2510Q CD digital signal processor* datasheet.
6. Sony, *CXD1199AQ CD-ROM decoder* datasheet (\[1] describes the CXD1815Q as
   nearly identical).
7. Sony service manuals: SCPH-5500 series, SCPH-7501, SCPH-9000 series,
   SCPH-100 series. The SCPH-1000 / 1001 manual was not found.
8. Redump, PlayStation firmware datfile: <http://redump.org/datfile/psx-bios/>;
   libretro database, `System.dat`:
   <https://github.com/libretro/libretro-database/blob/master/dat/System.dat>.
9. OpenBIOS, README and compatibility list:
   <https://github.com/pcsx-redux/nugget/tree/main/openbios>. Similarity-scan
   pin: `d985d45c49f68d27dd576b74acc1310eec29f597`.
10. Redump, subchannel sidecar collection: <http://redump.org/sbi/psx/>; the
    SBI layout is described in \[1] ("CD-ROM file formats"). No formal
    description of the LSD format was found.
11. PlayStation development wiki, motherboards and models:
    <https://playstationdev.wiki/ps1devwiki/>.
12. `ps1-tests`: <https://github.com/JaCzekanski/ps1-tests> (README).
13. Peter Lemon, `PSX`: <https://github.com/PeterLemon/PSX> (README).
14. Mednafen documentation, PlayStation module:
    <https://mednafen.github.io/documentation/psx.html>.
15. Libretro documentation, Beetle PSX:
    <https://docs.libretro.com/library/beetle_psx/>.
16. PSX DataCenter release lists: <https://psxdatacenter.com/>.
17. SingleStepTests `r3000`: <https://github.com/SingleStepTests/r3000>
    (README).
18. Amidog's test programs: <https://psx.amidog.se/doku.php?id=psx:download:cpu>.
19. `psx-hardware-tests`: <https://github.com/simias/psx-hardware-tests>
    (file names only; it has no README).
20. PSX diagnostics: <https://www.problemkaputt.de/psx-diag.htm>.
