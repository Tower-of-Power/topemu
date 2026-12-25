<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo 64 and 64DD: hardware research (slug `n64`)

- **Date:** 2026-12-23
- **Status:** research note for a new family. No implementation yet. The plan is in [plan.md](plan.md).
- **Scope:** the Nintendo 64 console (NTSC, PAL and MPAL boards) and the 64DD as a pluggable part. The iQue Player and the Aleck64 arcade board are out of scope.
- **Unknown range:** U-5100..U-5199.
- **Policy:** [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). This note was written from documentation only. No emulator source, vendor source or firmware disassembly was opened. Emulators are named from their public descriptions. Numbers in square brackets refer to [References](#references).

## Confidence labels used here

| Label | Meaning |
|---|---|
| `doc-verified` | Read in the cited page during this research session. |
| `doc-recalled` | Stated from the author's knowledge of the cited document; the page was not re-read in this session. The spec ticket of the component must re-read the section before code depends on the number. |
| `official-recalled` | NEC's VR4300 user's manual \[1], recalled, not re-read in this session. Same rule as `doc-recalled`. |
| `derived` | Arithmetic on `doc-verified` values, shown in the text. |
| `open` | Not settled by documentation; an unknown is proposed. |

Most numbers below are `doc-recalled`. That is deliberate honesty, not a weakness
to hide: the session had about one hour, and only the Video Interface, Audio
Interface, Peripheral Interface, PIF, CIC, joybus and ROM header pages were
re-read. Ticket R-SPEC-* in the plan re-reads each remaining source.

## 1. Summary

The Nintendo 64 (model NUS-001, 1996) has one 64-bit MIPS processor and one
large custom chip, the Reality Co-Processor (RCP). The RCP holds a programmable
vector processor (RSP), a rasteriser (RDP) and the interfaces to video, audio,
cartridge, controllers and memory. Games are cartridges. Each cartridge carries
a lockout chip (CIC) that the console's PIF microcontroller checks at boot.
(`doc-recalled` \[2].)

Three properties decide the cost of this family:

1. Games run their own microcode on the RSP. Geometry, lighting and audio
   mixing are programs, not fixed functions. The accurate path executes them
   (low-level emulation, LLE).
2. The RDP draws with exact integer rules: edge walking with sub-pixel
   coverage, a programmable colour combiner and blender, and a video output
   stage that filters the picture using coverage. A picture that is "close"
   is visibly wrong in anti-aliased edges and dithered gradients.
3. The processor is fast enough (93.75 MHz) that an exact interpreter will not
   reach real time on many hosts. A recompiler is required for play.

## 2. Hardware inventory

### 2.1 Processor: NEC VR4300

| Item | Value | Confidence |
|---|---|---|
| Part | NEC VR4300 family (µPD30200), marked NUS-CPU; later boards use a VR4310 shrink | `doc-recalled` \[2] |
| Architecture | MIPS III, 64-bit registers, 32 general registers, HI and LO, big-endian on this board | `official-recalled` \[1] ch. 1 |
| Clock | 93.75 MHz, 1.5 times the 62.5 MHz RCP clock | 93.75 MHz `doc-verified` \[3]; ratio `doc-recalled` |
| External bus | 32-bit multiplexed SysAD, so every 64-bit access is two bus beats | `official-recalled` \[1] ch. 12 |
| Pipeline | 5 stages: IC, RF, EX, DC, WB | `official-recalled` \[1] ch. 4 |
| Caches | 16 KiB instruction cache, 32-byte lines; 8 KiB data cache, 16-byte lines; both direct mapped | `official-recalled` \[1] ch. 11 |
| TLB | 32 entries, each maps two pages; page sizes 4 KiB to 16 MiB in powers of four | `official-recalled` \[1] ch. 5 |
| FPU | on-chip, IEEE 754 single and double, shares the integer data path, so FPU operations stall the pipeline | `official-recalled` \[1] ch. 7 |
| Timer | CP0 `Count` advances at half the pipeline clock; an interrupt (IP7) is raised when `Count` equals `Compare` | `official-recalled` \[1] ch. 6 |
| Identification | CP0 `PRId` reads implementation 0x0B; revision differs by board | `doc-recalled` \[2] |

Visible pipeline effects that software can observe (`official-recalled` \[1] ch. 4):

- Branch delay slot, and the "likely" branches that annul the slot when not taken.
- Load interlock: an instruction that uses the result of the load before it adds one cycle.
- Multi-cycle operations (`official-recalled` \[1] ch. 4, instruction cycle table): `MULT`/`MULTU` 5, `DMULT`/`DMULTU` 8, `DIV`/`DIVU` 37, `DDIV`/`DDIVU` 69 pipeline cycles; FPU add 3, multiply 5 (single) or 8 (double), divide and square root 29 (single) or 58 (double).
- CP0 hazards: a write to a CP0 register takes effect some stages later.
- Cache: a load from an address that is in the data cache does not reach the bus. Software that writes RDRAM through KSEG1 and reads through KSEG0 without a flush sees stale data. Almost no retail title depends on it; test ROMs do.

Exception model (`official-recalled` \[1] ch. 6): reset vector `0xBFC0_0000`;
TLB refill at `0x8000_0000` (32-bit) and `0x8000_0080` (64-bit, XTLB); general
exceptions at `0x8000_0180`; with `Status.BEV` set the base is `0xBFC0_0200`.
`Cause.ExcCode` values: 0 Int, 1 Mod, 2 TLBL, 3 TLBS, 4 AdEL, 5 AdES, 6 IBE,
7 DBE, 8 Sys, 9 Bp, 10 RI, 11 CpU, 12 Ov, 13 Tr, 15 FPE, 23 WATCH.

FPU exactness (`official-recalled` \[1] ch. 7 and 8): rounding mode and the
cause, enable and flag bits live in `FCR31`. The VR4300 raises the
**unimplemented operation** exception for cases the hardware does not handle
itself: denormal operands, most NaN operands, results that underflow with the
trap disabled, and conversions out of range. Which inputs take that path is a
known hard area; the test suite \[9] covers it (`doc-recalled`).

### 2.2 Reality Co-Processor: RSP

| Item | Value | Confidence |
|---|---|---|
| Core | MIPS-like 32-bit core, no multiply or divide, no exceptions except `BREAK`, no 64-bit operations | `doc-recalled` \[5] |
| Clock | 62.5 MHz (the RCP clock) | `doc-recalled` \[5] |
| Memory | 4 KiB data memory (DMEM) at `0x0400_0000`, 4 KiB instruction memory (IMEM) at `0x0400_1000`; 12-bit program counter | `doc-recalled` \[5] |
| CP0 | 16 registers that are the SP and DP interface registers, not a system control unit | `doc-recalled` \[5] |
| CP2 (vector unit) | 32 registers of 128 bits (8 lanes of 16 bits); one accumulator of 8 lanes × 48 bits; flag registers `VCO` (16 bits), `VCC` (16 bits), `VCE` (8 bits); divide input/output latches | `doc-recalled` \[5] |
| Vector operations | multiply families (`VMULF`, `VMULU`, `VMUDL/M/N/H`, `VMACF`, `VMACU`, `VMADL/M/N/H`, `VMULQ`, `VMACQ`, `VRNDP`, `VRNDN`), add and subtract with carry (`VADD`, `VSUB`, `VADDC`, `VSUBC`, `VABS`), `VSAR`, compares and clips (`VLT`, `VEQ`, `VNE`, `VGE`, `VCL`, `VCH`, `VCR`, `VMRG`), logic (`VAND` to `VNXOR`), reciprocal and inverse square root (`VRCP`, `VRCPL`, `VRCPH`, `VRSQ`, `VRSQL`, `VRSQH`), `VMOV`, `VNOP` | `doc-recalled` \[5] |
| Vector loads and stores | byte, short, long, double, quad, rest, packed, unsigned packed, half, fourth, wrap, transpose | `doc-recalled` \[5] |

The clamping rule of each multiply family, the flag rules of each compare, and
the reciprocal tables are documented by the community \[5] and checked by the
test suite \[9] (`doc-verified` that \[9] covers the RSP; the per-instruction
rules themselves are `doc-recalled`). The reciprocal and inverse-square-root
ROM tables are hardware constants that can be generated by a formula; the
formula must be taken from documentation, not from an emulator (unknown
proposed, section 8).

SP interface registers at `0x0404_0000` (`doc-recalled` \[5]): `SP_DMA_SPADDR`,
`SP_DMA_RAMADDR`, `SP_DMA_RDLEN`, `SP_DMA_WRLEN`, `SP_STATUS`, `SP_DMA_FULL`,
`SP_DMA_BUSY`, `SP_SEMAPHORE`; `SP_PC` at `0x0408_0000`.

### 2.3 Reality Co-Processor: RDP

The RDP reads a command list from RDRAM or from DMEM, one 64-bit word at a
time. The page \[6] has four parts: interface, commands, pipeline, hazards
(`doc-verified` for the section list; contents `doc-recalled`).

- Interface registers at `0x0410_0000`: `DP_START`, `DP_END`, `DP_CURRENT`, `DP_STATUS`, `DP_CLOCK`, `DP_BUSY`, `DP_PIPE_BUSY`, `DP_TMEM_BUSY` (`doc-recalled` \[6]).
- Command opcode: bits 61..56 of the first word. Triangles are `0x08`..`0x0F` (bit 0 Z-buffer, bit 1 texture, bit 2 shade), 4 to 22 words long. `0x24`/`0x25` texture rectangle and flipped; `0x26`..`0x29` the four syncs; `0x2A`..`0x2F` key, convert, scissor, primitive depth, other modes; `0x30` load palette; `0x32`..`0x35` tile size, load block, load tile, set tile; `0x36` fill rectangle; `0x37`..`0x3B` fill, fog, blend, primitive and environment colours; `0x3C` combine; `0x3D`..`0x3F` texture, depth and colour image (`doc-recalled` \[6]).
- Pipeline: edge walker and span generation with 4 sub-scanlines and per-pixel coverage (3 bits stored); texture memory of 4 KiB with 8 tile descriptors; texture formats RGBA, YUV, colour-indexed, IA, I at 4, 8, 16, 32 bits; perspective correction; level of detail with detail and sharpen modes; point, bilinear (three-sample) and "mid-texel" filters; colour combiner `(A - B) × C + D` with separate colour and alpha selectors and two cycles; blender with four selector pairs, fog, coverage and alpha compare; Z-buffer with a 14-bit compressed depth plus 4-bit delta-Z (two of those bits live in the hidden ninth bits of RDRAM); dither patterns (magic square, Bayer, noise) (`doc-recalled` \[6]).
- Cycle types: one-cycle, two-cycle, copy, fill. Copy and fill write several pixels per step and bypass most of the pipeline (`doc-recalled` \[6]).
- Hazards: commands whose effect depends on pipeline latency, hence the sync commands (`doc-verified` that \[6] has the section).

The ninth bit of each RDRAM byte matters: the frame buffer and Z-buffer use the
hidden bits for coverage and delta-Z, and the video output reads them back.
RDRAM must therefore be modelled as 9-bit storage for the RDP and VI
(`doc-recalled` \[6]\[7]).

### 2.4 Video Interface (VI)

Registers at `0x0440_0000`, in order (`doc-verified` \[7], "Configuration
Registers"): `VI_CTRL`, `VI_ORIGIN`, `VI_WIDTH`, `VI_V_INTR`, `VI_V_CURRENT`,
`VI_BURST`, `VI_V_TOTAL`, `VI_H_TOTAL`, `VI_H_TOTAL_LEAP`, `VI_H_VIDEO`,
`VI_V_VIDEO`, `VI_V_BURST`, `VI_X_SCALE`, `VI_Y_SCALE`, `VI_TEST_ADDR`,
`VI_STAGED_DATA`, 4 bytes apart.

`VI_CTRL` (`doc-verified` \[7]): bits 1..0 pixel type (0 off, 2 16-bit, 3
32-bit); bit 2 gamma dither; bit 3 gamma; bit 4 divot; bit 5 a test clock
enable that software leaves off; bit 6 serrate (interlace); bit 7 test mode;
bits 9..8 anti-alias mode (0 always fetch extra lines, 1 fetch when needed,
2 resample only, 3 replicate); bit 11 kill write enable; bits 15..12 pixel
advance; bit 16 de-dither.

| Standard | Half-lines per frame (`VI_V_TOTAL`+1) | Line length in quarter pixels (`VI_H_TOTAL`+1) | Leap | Confidence |
|---|---|---|---|---|
| NTSC | 526 progressive, 525 interlaced | 3094 | pattern 0, always leap A | `doc-verified` \[7] |
| PAL | 626 progressive, 625 interlaced | 3178 | pattern `0x15`, leap A 3183 and leap B 3184 over five fields | `doc-verified` \[7] |
| MPAL | as NTSC | 3090 progressive, 3089 interlaced | not read | `doc-verified` \[7] |

Standard windows (`doc-verified` \[7]): horizontal start/end NTSC 108/748,
PAL 128/768; vertical start/end NTSC `0x025`/`0x1FF`, PAL `0x05F`/`0x239`.

The VI does more than scan out. Its filters are part of the picture
(`doc-recalled` \[7]): anti-alias blending of edge pixels using coverage, the
divot filter (median of three for single-pixel holes), de-dither (restores
5-bit colour that the RDP dithered, using the eight neighbours), gamma and
gamma dither, and horizontal and vertical resampling with `VI_X_SCALE` and
`VI_Y_SCALE`. Known errata on the scale registers and a crash for widths
below 8 are recorded on the page (`doc-verified` \[7]).

### 2.5 Audio Interface (AI)

Registers at `0x0450_0000` (`doc-verified` \[8]): `AI_DRAM_ADDR`, `AI_LENGTH`
(18 bits), `AI_CONTROL`, `AI_STATUS`, `AI_DACRATE` (14 bits), `AI_BITRATE`.
Output is 16-bit stereo only. The sample rate is the video clock divided by
`AI_DACRATE + 1` (`doc-verified` \[8]); a value of 1103 gives about
44.1 kHz on NTSC (`derived`). The interface holds one playing buffer and one
queued buffer; the interrupt is raised when a buffer **starts**, not when it
ends (`doc-verified` \[8]). A carry bug in the DMA address is documented as a
hardware defect (`doc-verified` \[8]); the exact condition is `doc-recalled`
and proposed as an unknown.

There is no sound chip. Audio is mixed by RSP microcode and by the main
processor.

### 2.6 Peripheral Interface (PI) and cartridge bus

Registers at `0x0460_0000` (`doc-verified` \[10]): `PI_DRAM_ADDR`,
`PI_CART_ADDR`, `PI_RD_LEN`, `PI_WR_LEN`, `PI_STATUS`, then for each of two
domains `LAT`, `PWD`, `PGS`, `RLS`. `LAT` is the latch time, `PWD` the strobe
width, `RLS` the release time, each in RCP cycles minus one; the page size is
`2^(PGS+2)` bytes. Retail ROMs use `LAT` 64, `PWD` 18, `PGS` 7, `RLS` 3
(`doc-verified` \[10]). Length registers hold the byte count minus one and a
write starts the DMA; `PI_DRAM_ADDR` bit 0 is fixed at zero and misaligned
transfers behave oddly (`doc-verified` \[10]; the exact odd-length rule is
`open`).

Cartridge bus address ranges (`doc-verified` \[10]):

| Range | Domain | Use |
|---|---|---|
| `0x0500_0000`–`0x05FF_FFFF` | 2 | 64DD registers |
| `0x0600_0000`–`0x07FF_FFFF` | 1 | 64DD ROM |
| `0x0800_0000`–`0x0FFF_FFFF` | 2 | cartridge SRAM (and FlashRAM, `doc-recalled`) |
| `0x1000_0000`–`0xFFFF_FFFF` | 1 | cartridge ROM |

### 2.7 Serial Interface (SI), PIF and CIC

- SI registers at `0x0480_0000`: `SI_DRAM_ADDR`, `SI_PIF_AD_RD64B`, `SI_PIF_AD_WR4B`, `SI_PIF_AD_WR64B`, `SI_PIF_AD_RD4B`, `SI_STATUS` (`doc-recalled` \[2]).
- PIF: a microcontroller with 1984 bytes of ROM and 64 bytes of RAM (`doc-verified` \[11]), visible at `0x1FC0_0000` (ROM) and `0x1FC0_07C0` (RAM) (`doc-recalled` \[2]). The ROM differs between NTSC and PAL and the region is fixed in it (`doc-verified` \[11]). Whether MPAL consoles carry a third ROM is `doc-recalled` (yes) and listed as an open question.
- PIF RAM byte `0x3F` is a command byte (`doc-verified` \[11]). During boot: `0x08` ends the boot phase (it must arrive within about five seconds, and it enables the reset button), `0x10` locks the ROM out, `0x20` fetches the checksum, `0x40` runs the checksum. While running: `0x01` configures a joybus frame, `0x02` starts the CIC challenge. Bit `0x80` is set by the PIF on completion.
- CIC variants and seeds (`doc-verified` \[11]\[12]): 6101, 6102/7101 and 7102 seed `0x3F`; 6103/7103 seed `0x78`; 6105/7105 seed `0x91`; 6106/7106 seed `0x85`. Each has a 6-byte expected checksum of the cartridge boot code. The 6105/7105 additionally answers a 15-byte challenge with a transform that only that chip implements; the others invert the bits (`doc-verified` \[12]). The 64DD boot chip (8303) and the arcade chip (5101) are listed without seeds (`doc-verified` \[12]).

### 2.8 Joybus devices

Commands (`doc-verified` \[13]): `0xFF` reset and identify, `0x00` identify,
`0x01` controller state, `0x02`/`0x03` read/write pak (32 data bytes plus a
CRC), `0x04`/`0x05` read/write EEPROM block (8 bytes), `0x06`..`0x08`
cartridge clock identify, read block, write block, `0x13`..`0x15` keyboard and
Game Boy link commands. `0x09`..`0x0D` belong to the voice unit and are not
documented (`doc-verified` \[13]).

Identifiers (`doc-verified` \[13]): controller `0x0500`, voice unit `0x0001`,
mouse `0x0200`, keyboard `0x0002`, 4 kbit EEPROM `0x0080`, 16 kbit EEPROM
`0x00C0`, cartridge clock `0x0010`.

Pak address check: 5 bits, the XOR of a table entry per set address bit
(table for bits 15 down to 5: `01 1A 0D 1C 0E 07 19 16 0B 1F 15`). Pak data
check: CRC-8, polynomial `0x85`, seed 0 (`doc-verified` \[13]).

Paks (`doc-recalled` \[2]): Controller Pak (32 KiB battery RAM, 256-byte
pages with a file-system the games write themselves); Rumble Pak (motor on a
write to the top address block); Transfer Pak (a Game Boy cartridge slot with
power, bank and status registers, the cartridge visible in a window); Bio
Sensor (one title).

### 2.9 Memory: RDRAM, RI, MI

- RDRAM: 4 MiB on the board, 8 MiB with the Expansion Pak (the Jumper Pak is a terminator). 9-bit bytes (section 2.3). Registers of the RDRAM modules at `0x03F0_0000`, RDRAM Interface at `0x0470_0000` (`doc-recalled` \[2]).
- MIPS Interface at `0x0430_0000`: `MI_MODE`, `MI_VERSION`, `MI_INTERRUPT`, `MI_MASK`. Six RCP interrupt sources (SP, SI, AI, VI, PI, DP) are merged into processor interrupt line 0 (`doc-recalled` \[2]).

Physical memory map (`doc-recalled` \[2] unless a section above verifies the row):

| Range | Device |
|---|---|
| `0x0000_0000`–`0x007F_FFFF` | RDRAM (first 4 MiB always, second with the Expansion Pak) |
| `0x03F0_0000`–`0x03FF_FFFF` | RDRAM module registers |
| `0x0400_0000`–`0x0400_1FFF` | RSP DMEM and IMEM |
| `0x0404_0000`, `0x0408_0000` | SP registers, SP program counter |
| `0x0410_0000`, `0x0420_0000` | DP command registers, DP span registers |
| `0x0430_0000` … `0x0480_0000` | MI, VI, AI, PI, RI, SI, one megabyte apart |
| `0x0500_0000`–`0x1FBF_FFFF` | cartridge bus (section 2.6) |
| `0x1FC0_0000`–`0x1FC0_07FF` | PIF ROM and RAM |
| `0x1FD0_0000`–`0x7FFF_FFFF` | cartridge bus |

### 2.10 Clock tree

| Clock | Value | Derivation | Confidence |
|---|---|---|---|
| Video clock, NTSC | 535 500 000 / 11 Hz ≈ 48 681 818.18 Hz | The page gives 13.6 VI clocks per chroma period; NTSC chroma is 315/88 MHz; 315/88 × 68/5 MHz. The development kit's constant is 48 681 812 (`doc-recalled`); which of the two the crystal really gives is `open` | `derived` from \[7] |
| Video clock, PAL | 49 656 530 Hz = 4 433 618.75 Hz × 11.2 | 11.2 VI clocks per chroma period | `derived` from \[7] |
| Video clock, MPAL | ≈ 48 628 322 Hz = PAL-M chroma × 13.6 | PAL-M chroma is 227.25 × the NTSC line rate (4 500 000 / 286 Hz). The development kit's constant is 48 628 316 (`doc-recalled`) | `derived` from \[7] |
| RCP clock | 62.5 MHz | from a second crystal (250/17 MHz × 17/4) | `doc-recalled` \[3]; the crystal value is `open` |
| Processor clock | 93.75 MHz = RCP clock × 3/2 | PLL ratio set by pins | `doc-verified` value \[3], `official-recalled` mechanism |
| `Count` rate | 46.875 MHz | half the processor clock | `official-recalled` \[1] |
| NTSC field rate | video clock / (3094 × 262.5) ≈ 59.94 Hz interlaced; / (3094 × 263) ≈ 59.83 Hz progressive | from the table in 2.4; the line length is counted in video-clock periods, four per pixel | `derived` |
| PAL field rate | video clock / (≈3178.6 × 312.5) ≈ 50.0 Hz | from the table in 2.4, leap included | `derived` |

Two unrelated clock domains (video and RCP) feed one deterministic machine.
[ADR-0059](../../adr/0059-nintendo-64-family.md) §2 puts both on one tick grid.

### 2.11 Interrupts

| Processor line | Source | Confidence |
|---|---|---|
| IP2 | RCP: SP, SI, AI, VI, PI, DP through `MI_INTERRUPT` and `MI_MASK` | `doc-recalled` \[2] |
| IP3 | cartridge (64DD uses it) | `doc-recalled` \[2] |
| IP4 | reset button (pre-NMI; the NMI follows about half a second later) | `doc-recalled` \[2]\[11] |
| IP5, IP6 | development hardware | `doc-recalled` \[2] |
| IP7 | `Count` = `Compare` | `official-recalled` \[1] |

### 2.12 Media

Cartridge (Game Pak): mask ROM, 4 to 64 MiB, big-endian. A 64-byte header and
4032 bytes of boot code (IPL3) that the PIF checks against the CIC
(`doc-recalled` \[14]\[11]). Header fields (`doc-verified` \[14]): `0x3B`
category (`N` cartridge, `D` 64DD disk, `C`/`E` expandable), `0x3C`–`0x3D`
unique code, `0x3E` destination, `0x3F` version. The header does **not** name
the save type. A homebrew header extension reuses `0x3F`-area fields to
declare save type, clock and Expansion Pak use (`doc-verified` \[14]).

Save hardware (`doc-recalled` \[2]\[13]):

| Type | Size | Where |
|---|---|---|
| EEPROM 4 kbit | 512 bytes, 64 blocks of 8 | joybus channel 4 |
| EEPROM 16 kbit | 2048 bytes, 256 blocks of 8 | joybus channel 4 |
| SRAM | 32 KiB | cartridge bus domain 2 |
| SRAM, banked | 96 KiB (three banks) | one title |
| FlashRAM | 128 KiB, command driven (identify, erase sector, write page, read) | cartridge bus domain 2 |
| Cartridge clock | joybus commands `0x06`..`0x08` | one title |

Copy protection is the CIC (section 2.7) plus software checks that probe save
hardware. There is no encryption.

64DD (`doc-recalled` \[15]): a magnetic disk drive under the console on the
cartridge-bus expansion connector. Disks hold about 64 MiB in zones with a
writable part whose size depends on the disk type. The drive has its own
registers in domain 2, a 4 MiB ROM with boot code and fonts in domain 1, a
real-time clock, and it ships with the Expansion Pak. Japan only; fewer than
ten retail disks. Expansion disks combine with a cartridge that stays
inserted, which is the composition case for this part.

### 2.13 Controllers and peripherals worth supporting

Standard controller (14 buttons, one 8-bit signed two-axis stick whose
physical range is smaller than the 8 bits allow), the three common paks,
mouse (64DD titles), voice unit (two titles, undocumented commands: `open`),
keyboard (network disk only: defer). Four ports.

### 2.14 Firmware

| Image | Size | Required | SHA-1 | Confidence |
|---|---|---|---|---|
| PIF ROM, NTSC | 1984 bytes | yes for Exact | `b7a0070cbe4b9bcaa08ec0b76b8c4955b2ae535a` | hash `reference`: two catalogues agree (read 2026-12-24), **no dump hashed here** |
| PIF ROM, PAL | 1984 bytes | yes for Exact, PAL | `15c23c3b671a8828302603f30c81d464b24a7fb1` | same |
| PIF ROM, MPAL | 1984 bytes | yes for Exact, MPAL | `a749c815e858a2487f4105022d23e7001ee6f0ec` | same |
| 64DD ROM, Japan retail | 4 MiB | only with the 64DD | `bf861922dcb78c316360e3e742f4f70ff63c9bc3` | hash `doc-recalled`, **unverified** |

Emulators also use files of 2,048 bytes that hold the PIF RAM behind the ROM.
Their hashes are different (`9174eadc…` for NTSC and `46cae59d…` for PAL, which
an earlier version of this table gave for the ROM alone).

The project's firmware pool has no Nintendo 64 image today, so none of these
hashes could be checked. No free replacement of the PIF ROM is known to the
author. The usual substitute is to start the machine in the state the PIF
leaves it (registers and PIF RAM after the boot ROM ran, by CIC type) and jump
to the cartridge boot code; that state is documented \[11]. The cartridge boot
code (IPL3) is part of each game image, and a free one exists for homebrew
\[16] (`doc-verified` that the SDK ships one).

### 2.15 Models, regions, library

One console design (NUS-001) with region variants that differ in the video
clock crystal, the PIF ROM, the cartridge slot shape and the video encoder.
Board revisions NUS-CPU-01 to -09 change the encoder and the processor shrink,
not the digital behaviour, as far as documentation says (`doc-recalled` \[3];
`open` for anything timing-related). Regions: NTSC (Japan, North America),
PAL (Europe, Australia), MPAL (Brazil).

Library: about 388 retail cartridges worldwide (`doc-recalled`);
section 2.16 has counts from a catalogue. No cartridge
has a coprocessor. What titles need beyond the base machine: the save type
(by database), the CIC type (detectable from the boot code checksum), the
Expansion Pak (a few require it, several dozen use it), the Transfer Pak
(about twenty), the voice unit (two), the cartridge clock (one), the banked
SRAM (one).

### 2.16 Library by the numbers

Counted on 2026-12-24 from the catalogue of `mupen64plus-core` \[24]
(`data/mupen64plus.ini`, commit `eb403312affbf1e17ad3338367e9a998b2dc90a0`),
which lists images by MD5. Only facts were taken. The count covers retail
images marked as verified dumps: 919 images with 488 different names. A title
with another name in another region counts once for each name, so these are
more than the 388 cartridges usually given. An image without a save entry is
counted as "not listed", not as "none".

| Save memory | Images | Names |
|---|---:|---:|
| None on the cartridge | 456 | 239 |
| EEPROM, 4 Kbit | 188 | 92 |
| EEPROM, 16 Kbit | 56 | 31 |
| SRAM | 62 | 32 |
| Flash | 66 | 25 |
| Not listed | 91 | 73 |

| Accessory | Images | Names |
|---|---:|---:|
| Controller Pak | 583 | 312 |
| Rumble Pak | 610 | 329 |
| Transfer Pak | 48 | 22 |
| Four controllers | - | 235 |

Four names have another save type in another region, so the save type belongs
to the image and not to the title.

Odd cases, by MD5:

| Images | What is odd |
|---|---|
| `7C8EFCF4FBA28F9F5B5EA10A71283BF3` | Uses a heart-rate sensor on a controller. |
| `25B297143E9E5CCBB4B80A7FB6AF399B`, `464211ABB602EE1005974D2D835A3BCF`, `C70B0B680807F2B8C2C3D5DC495FA8C2` | The catalogue turns the Expansion Pak off for them. |
| `1280C78F286FC1C437A4905EE42C47F1`, `E0BCB2758EDF0AC6AB7DB36D98E1E57C` | Use the voice unit. The catalogue also changes their audio DMA time. |
| `2859090D78581E0925A3AF8045E81E4B` and 14 images of the same family | The catalogue gives them a longer serial DMA. They read whole cartridges through the Transfer Pak. |

The catalogue changes the speed of `Count` for 26 further images. That is a
property of an emulator that does not count pipeline time, not of the
cartridges.

The catalogue has no CIC type. It follows from the checksum of the boot code
in each image (section 2.14), so the loader finds it and needs no list.

`crates/top-n64/src/save_table.rs` holds the compiled-in save-memory and
lockout-chip table extracted from the PCB-verified, single-ROM retail subset of
the MAME `hash/n64.xml` software list \[26] (CC0-1.0, keyed by SHA-1 of the
console-order image, with no titles). Cartridges not in that subset fall back
to the homebrew header or to no save memory (`SaveProvenance::Unknown` reported
by `top-runtime`).

## 3. What TopEmu already has

| Need | Existing crate | Use |
|---|---|---|
| Time, two clock domains | `top-time` | rationals for the video and RCP clocks; a new domain id is assigned at integration |
| State, snapshots | `top-state`, `top-state-derive` | POD state for every chip; RDRAM as dirty-page blocks |
| Bus cycle types, observers | `top-bus` | debugger hooks |
| Audio | `top-audio` | the AI output is a plain stereo stream at a programmable rate |
| Cartridge identity | `top-cart`, `top-content` | hash identification; byte-order normalisation of the three dump layouts is new |
| Game Boy cartridge | `top-gb`, `top-sm83` | the Transfer Pak holds a real Game Boy cartridge; only the cartridge side (mapper and RAM) is needed, not the Game Boy processor |
| Deterministic floating point | `top-v810` (`float` module) | integer-only IEEE arithmetic exists for one processor; the plan asks to lift it into a shared crate |
| Presentation | `top-gfx`, `top-gfx-gl`, `top-enhance`, `top-shader` | frame output; interlaced output is a foundation the guardian's plan already names |
| Debugger | `top-host-api` (`debug/family`), `top-probe` | family extension module |
| Machine assembly pattern | `top-machine-a8`, `top-systems` | the pattern for `top-machine-n64` |

Nothing reusable exists for: a 64-bit MIPS processor, the RSP, the RDP, the
VI filters, the joybus, the PIF, FlashRAM, the 64DD.

## 4. What is new

Chips: VR4300 (processor, TLB, FPU, caches), RSP (scalar core and vector
unit), RDP (exact software rasteriser), VI (timing and filters), AI, PI, SI,
MI, RI and RDRAM, PIF with CIC models, joybus devices, cartridge saves, 64DD.

Engines: a cached interpreter and a recompiler for the VR4300 and for the RSP;
an exact software RDP on worker threads; later a GPU RDP that equals it.

## 5. Test-ROM suites

| Suite | Licence | Covers | Confidence |
|---|---|---|---|
| n64-systemtest \[9] (successor: nemu64-test) | MIT | CP0 64-bit registers, `LL`/`SC`, exceptions (overflow, unaligned, trap, break, syscall), TLB, 8/16/32/64-bit access to RAM, ROM, RSP memory and PIF, the RSP; optional timing, cycle and CP0-hazard sets. Self-judging | `doc-verified` \[9] |
| PeterLemon/N64 \[17] | Unlicense | directories for processor, RSP, RDP, RCP, RDRAM, input, interrupt, sound, video and frame buffer tests; results are shown on screen and compared by eye or by frame hash; the author tests on hardware | `doc-verified` \[17] |
| Dillonb/n64-tests \[18] | none shown | basic processor instruction tests for young emulators; pass is reported in a register | `doc-verified` \[18]; without a licence it can be run, not redistributed |
| libdragon test ROM \[16] | Unlicense | SDK self-tests that exercise RSP, RDP, timers, interrupts and DMA on hardware | `doc-recalled` (the README does not describe it) |
| parallel-rdp conformance \[19] | MIT | about 150 randomised RDP tests and a VI set that compare a renderer with the software reference, pixel for pixel | `doc-verified` \[19] |

No per-instruction vector set comparable to the ones used for the 6502, SM83
or 68000 exists for the VR4300 or for the RSP. The search of 2026-12-24 covered
the repositories of the `SingleStepTests` organisation, whose only sets with
the same instruction family are for an R3000 \[25], and the public
repositories that name the VR4300, the R4300 or the RSP with tests. That set
was generated from an emulator, by its own README covers basic behaviour, and
has 32-bit registers, no 64-bit operations and no floating-point unit, so it
would test the easy part only.

### 5.1 Where our expected values come from

| Part | Source of expected values | Format | Where the data lives |
|---|---|---|---|
| VR4300, FPU, TLB, RSP | the results that n64-systemtest checks on consoles, and the examples and tables of NEC's manual | literals in unit tests, each group with its source | in the tests of the crate |
| RDP | the software reference renderer, run on synthetic command lists | a digest of images, depth and hidden bits for each group of lists | in the tests of `top-rdp`; the lists come from a fixed pseudo-random sequence in the same file |
| Whole machine | the suites in the table above, run as programs | self-judging, or a frame digest | the test pool, by hash; not in the repository |

There is no generator of processor vectors from an emulator. Such vectors
would repeat the faults of that emulator, and the suite above has results from
consoles for the same instructions. The renderer is another case: no list of
console results exists for it, and the reference is the contract. To make the
digests again, build the renderer's C core without its front ends, write the
lists of the test to files with the test's own dump, run them from the same
start memory, and take the digest over the same bytes.

## 6. Reference emulator candidates

Named from their public descriptions only; nobody in this thread opened their source.

| Emulator | Licence | Trusted for | Note |
|---|---|---|---|
| ares \[20] | ISC | whole-system accuracy; the homebrew SDK calls it the only emulator that reproduces the hardware accurately (`doc-verified` \[16]); also emulates the 64DD | already the project's reference for cross-system composition |
| Angrylion RDP Plus \[21] | old MAME licence file | the pixel-exact software RDP and VI filters; the renderer other projects measure against | RDP and VI only |
| parallel-rdp \[19] | MIT | a GPU (compute shader) RDP that aims at bit-exactness with the software reference; known gaps: chroma key and some texture-load edge cases (`doc-verified`) | the proof that an exact GPU renderer is possible, and the model for foundation D |
| CEN64 \[22] | BSD-3-Clause | pipeline-level VR4300 and RSP timing ("cycle-accurate", `doc-verified` as a claim) | development stopped; comparison voice for processor timing |
| gopher64 \[23] | GPL-3.0 | compatibility; uses parallel-rdp | written in Rust: comparison reference; transliteration risk is high, so close it before writing |
| MAME `n64` | GPL-2.0+ / BSD | a third voice on specific points | slow, not a pixel reference |

Proposal: **ares** as the reference for the family, **Angrylion RDP Plus** as
the named reference for RDP pixels and VI filters, CEN64 and n64-systemtest
results as the comparison for processor timing. The CLEAN-ROOM table row is
added by the guardian after reading this note.

## 7. Open questions for the owner or the guardian

1. PIF ROM: required for Exact (proposed), with a direct boot from the documented post-boot state as a convenience option for users without the file? The plan assumes yes.
2. HLE of common microcodes is proposed as a later, optional Play engine, never the default. Confirm that the default Play profile stays LLE with a recompiled RSP.
3. 64DD: in the plan as the last phase. It needs its ROM and disk images that are rare. Keep, or park?
4. MPAL: supported as a clock and PIF variant if a PIF image is found; otherwise NTSC and PAL only.
5. Voice unit: parked until documentation of commands `0x09`..`0x0D` exists.

## 8. Unknowns proposed (range U-5100..U-5199)

Sub-ranges: VR4300 U-5100..5119, RSP U-5120..5134, RDP U-5135..5154, VI and AI
U-5155..5164, PI, SI, PIF, CIC and joybus U-5165..5179, cartridge saves and
paks U-5180..5189, 64DD U-5190..5199. Files are written when the code path
exists; this list reserves the questions.

| Number | Question |
|---|---|
| U-5100 | Which FPU operand classes raise the unimplemented-operation exception on the VR4300, per instruction? |
| U-5101 | Exact pipeline latency of each CP0 write (the "hazard" counts) as software observes them |
| U-5102 | `Random` register sequence relative to instruction timing |
| U-5103 | Bus and cache-refill timing of the SysAD interface in RCP cycles |
| U-5120 | Generating rule of the RSP reciprocal and inverse-square-root tables, from documentation |
| U-5121 | What the reserved scalar opcodes of the RSP do |
| U-5122 | RSP pipeline timing visible to the main processor (halt, single-step, DMA overlap) |
| U-5135 | RDP command timing: when `DP_STATUS` busy bits clear relative to pixels written |
| U-5136 | Texture-load edge cases that the GPU reference lists as gaps |
| U-5137 | Chroma-key combiner behaviour |
| U-5155 | VI behaviour for out-of-specification register values (width below 8, scale errata) |
| U-5156 | AI DMA address carry defect: exact condition (settled, `ai.rs`) |
| U-5157 | AI length written with two buffers held, or zero |
| U-5158 | SI 4-byte transfers and register readback |
| U-5165 | PI DMA with odd length or misaligned address: settled towards memory (`pi.rs`), open towards the bus |
| U-5166 | PIF timing: joybus frame duration and the five-second boot window in RCP cycles |
| U-5167 | MPAL PIF ROM identity |
| U-5180 | FlashRAM command timing and the manufacturer identifiers games accept |
| U-5181 | Voice unit commands `0x09`..`0x0D` |
| U-5190 | 64DD seek and transfer timing by zone |

## References

1. NEC, *VR4300, VR4305, VR4310 User's Manual* (document U10504E). Chapters cited inline. Not re-read in this session.
2. N64brew wiki, *Memory map*, *MIPS Interface*, *Serial Interface*, *Controller Pak*, *Transfer Pak* and related pages, <https://n64brew.dev/wiki/Main_Page>. Not re-read in this session.
3. N64brew wiki, *Motherboard*, <https://n64brew.dev/wiki/Motherboard>, section "CPU". Read 2026-12-23.
4. (unused)
5. N64brew wiki, *Reality Signal Processor*, <https://n64brew.dev/wiki/Reality_Signal_Processor>, sections "Specs", "RSP CPU core", "RSP CPU pipeline", "RSP interface". Section list read 2026-12-23.
6. N64brew wiki, *Reality Display Processor*, <https://n64brew.dev/wiki/Reality_Display_Processor>, sections "RDP interface", "RDP commands", "RDP pipeline", "RDP hazards". Section list read 2026-12-23.
7. N64brew wiki, *Video Interface*, <https://n64brew.dev/wiki/Video_Interface>, sections "Configuration Registers" and "Derivation of numbers". Read 2026-12-23.
8. N64brew wiki, *Audio Interface*, <https://n64brew.dev/wiki/Audio_Interface>, section "Registers". Read 2026-12-23.
9. lemmy-64, *n64-systemtest*, README, <https://github.com/lemmy-64/n64-systemtest>. Read 2026-12-23.
10. N64brew wiki, *Peripheral Interface*, <https://n64brew.dev/wiki/Peripheral_Interface>. Read 2026-12-23.
11. N64brew wiki, *PIF-NUS*, <https://n64brew.dev/wiki/PIF-NUS>, sections "Internal ROMs and RAM", "RAM-based communication protocol", "IPL3 checksum algorithm". Read 2026-12-23.
12. N64brew wiki, *CIC-NUS*, <https://n64brew.dev/wiki/CIC-NUS>, sections "Variants", "Command Challenge". Read 2026-12-23.
13. N64brew wiki, *Joybus Protocol*, <https://n64brew.dev/wiki/Joybus_Protocol>. Read 2026-12-23.
14. N64brew wiki, *ROM Header*, <https://n64brew.dev/wiki/ROM_Header>. Read 2026-12-23.
15. N64brew wiki, *64DD*, <https://n64brew.dev/wiki/64DD>. Not re-read in this session.
16. libdragon, README, <https://github.com/DragonMinded/libdragon>. Read 2026-12-23.
17. PeterLemon, *N64*, README and directory list, <https://github.com/PeterLemon/N64>. Read 2026-12-23.
18. Dillonb, *n64-tests*, README, <https://github.com/Dillonb/n64-tests>. Read 2026-12-23.
19. Themaister, *parallel-rdp*, README, <https://github.com/Themaister/parallel-rdp>. Read 2026-12-23.
20. ares, README, <https://github.com/ares-emulator/ares>. Read 2026-12-23.
21. ata4, *angrylion-rdp-plus*, README, <https://github.com/ata4/angrylion-rdp-plus>. Read 2026-12-23.
22. n64dev, *cen64*, README, <https://github.com/n64dev/cen64>. Read 2026-12-23.
23. gopher64, README, <https://github.com/gopher64/gopher64>. Read 2026-12-23. Similarity-scan pin: `922368c71c05f7df145b3168c6f6c071b99d8cd5`.
24. mupen64plus, *mupen64plus-core*, `data/mupen64plus.ini`, <https://github.com/mupen64plus/mupen64plus-core>, commit `eb403312affbf1e17ad3338367e9a998b2dc90a0`. Read 2026-12-24 for facts; no data was copied except for the hashes in section 2.16.
25. SingleStepTests, *r3000*, <https://github.com/SingleStepTests/r3000>. README and list of repositories read 2026-12-24.
26. MAME, `hash/n64.xml` (CC0-1.0), <https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/hash/n64.xml>, commit `043dda967f580d5d926124c2f866b9e5ce46f663`. Read 2026-12-25 for PCB-verified chip facts and SHA-1 digests; no titles were taken.
