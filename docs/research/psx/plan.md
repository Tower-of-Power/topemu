<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sony PlayStation: plan

- **Date:** 2026-12-23
- **Slug:** `psx`. Unknown range: U-4500..U-4599.
- **Input:** [the research note](README.md). Section numbers below (§) refer
  to it.
- **Status:** in progress. Epic
  [#2805](https://github.com/Tower-of-Power/topemu/issues/2805) with the issues
  of the first milestone (W, C, G, B, M and T1, V1, V2, V10, S1, D1, P1).

## 1. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | **Scope.** The console: SCPH-1000 to SCPH-9000 series and the PSone, in the three regions, selected as a console profile. | Development stations, the arcade boards on the same chipset, the Video CD model and the PocketStation as a stand-alone handheld: other machines, later if ever. |
| D2 | **Reference emulator: Mednafen `psx`.** Then compare with PCSX-Redux, ares, MAME and DuckStation. DuckStation may be read; no code copied or transliterated; nothing bundled. | DuckStation as the reference: its licence forbids derived work and non-commercial use only, and it carries per-title settings, which may not enter a contract. |
| D3 | **The exact interpreter comes first and stays the reference.** `top-r3000` steps one instruction at a time with the load delay, the branch delay, the instruction cache and bus waits modelled. A block-timed engine is added beside it later and must produce the same architectural state. | A cached interpreter or a recompiler first: it would decide the CPU interface before the exact behaviour is pinned. |
| D4 | **One tick grid per console model, with every edge a whole tick** ([ADR-0053](../../adr/0053-playstation-family.md) §2). The video clock is a rational of the system clock (33,868,800 Hz): NTSC 15625/9856 (the colour standard's exact value, 53,693,181.8 Hz), PAL 2804/1785 (53,203,425.9 Hz), PSone PAL 11/7. | The system clock as the tick, with a saved remainder for the picture: no dot or line edge would be a tick. A free-running second oscillator: not deterministic. |
| D5 | **An exact software rasteriser is the truth.** It lives in `top-psx-gpu`, draws into the 1024 × 512 cell array and is bit-identical on every host. Worker threads may split the work, outside the determinism boundary, with a result that does not depend on thread timing. Enhanced drawing sees the machine's output through the draw list of ADR-0044. A GPU renderer comes later and must match it. | A hardware renderer first: titles read the frame buffer back, and results would vary by graphics card. |
| D6 | **Drawing time follows the reference** until hardware measurements exist (U-4521): a per-primitive cost that drives the GPUSTAT ready bits and DMA completion. | Instant drawing: some titles hang or run too fast. |
| D7 | **The CD-ROM controller is a behavioural model of the sub-CPU**, written from the documented command protocol, with the decoder chip (FIFOs, sector buffer, XA) modelled as hardware. | Running the sub-CPU's mask ROM: it would add a second firmware image that almost nobody has, for behaviour the documentation already describes. |
| D8 | **Firmware is required and never replaced by host code.** Images are recognised by SHA-1, one table per region and console model. No kernel call is intercepted in any profile and no boot step is patched out. The free OpenBIOS is one more firmware image the user may supply; shipping it is an open owner question, because its documentation says it was written from a retail dump. The plan assumes a required firmware file. | High-level kernel emulation and "fast boot" patches: forbidden by the owner rule, and a source of title-specific differences. |
| D9 | **The licence check is answered from the disc's identity.** A disc image cannot carry the lead-in wobble, so the importer derives a lead-in licence property from the licence text in the disc's system area. The drive reports it as the real drive would report the wobble. Discs without it are unlicensed; a console option "drive accepts unlicensed discs" (off by default, the equivalent of a hardware modification) lets homebrew start. | Reporting every disc as licensed: titles that test for a modified drive would then fail. |
| D10 | **Subchannel protection uses the disc's real subchannel.** The importer merges an SBI or LSD sidecar, or the subcode of a CHD. Without it the title fails as on a bad copy, and the desktop says why. | Patching the title, or synthesising the key from a database: the first changes guest code; the second may come later as an importer repair, clearly labelled. |
| D11 | **Controllers and memory cards are parts in a tree**: port → multitap → pad or card, in the vocabulary of ADR-0041. A memory card is a medium with its own file. *Amended 2026-12-24:* the card is a unit of ADR-0070 (§2.4), with an identity of its own; a supplied card image is imported. | Fixed controller slots in the machine: the multitap and card swapping would become special cases. |
| D12 | **Two execution profiles.** Exact: the interpreter with every timing rule this plan specifies. Play: the block-timed engine and coarser device synchronisation, selected only after it passes a parity run against Exact. | One profile: the exact interpreter alone may not reach full speed on small hosts. |
| D13 | **Line length model: 3412.5 video clocks (NTSC) and 3405 (PAL)**, as the television standards require, with U-4520 open. | 3413 / 3406 from the older notes: they give refresh rates that the same specification contradicts. |
| D14 | **Sound leaves the SPU at 44,100 Hz** and `top-audio` converts to the canonical grid. CD-DA and XA audio enter the SPU as on the hardware, so volume, reverb and capture buffers apply to them. | Mixing CD audio on the host side: reverb on CD audio and the capture buffers would be lost. |
| D15 | **The early and the later GPU are two profiles of one crate**, chosen by the console model. | Only the later GPU: a few early titles depend on the first one's behaviour. |
| D16 | **The parallel and serial ports are connectors with pluggable parts.** A parallel-port ROM is user media by hash. The serial link joins two machines through the multi-machine bench (ADR-0040) later. | Leaving the ports out of the bus: firmware probes them at start-up. |

## 2. Crate map

| Crate | Layer | Contents |
|---|---|---|
| `top-r3000` | chip | MIPS I instruction decode and semantics, the pipeline hazards (load and branch delay), coprocessor 0 of the LR33300 family, the 4 KiB instruction cache and cache isolation, exceptions, the coprocessor interface, disassembler. Depends on `top-state`. |
| `top-gte` | chip | GTE registers, commands, flags, the division table, cycle counts. Plugs into the coprocessor interface of `top-r3000`. |
| `top-psx-gpu` | chip | GP0 / GP1 decode, command FIFO, VRAM, the exact rasteriser, display read-out (15 and 24 bits, interlace), the two chip profiles, draw-list emission. |
| `top-psx-spu` | chip | voices, ADPCM, Gaussian interpolation, envelopes, noise, pitch modulation, reverb, capture buffers, IRQ address, transfer FIFO. |
| `top-mdec` | chip | run-length decode, dequantisation, inverse transform, colour conversion, the command state machine. |
| `top-psx-cdc` | chip | host register banks and FIFOs, the command state machine, drive mechanics (spin, seek, read, play), XA filter and ADPCM decoder, subchannel Q, licence report. Depends on `top-disc`. |
| `top-psx` | family | memory map and bus decode, memory control, interrupt controller, DMA, timers, the two serial ports, controller and memory card devices, expansion connectors, console profiles, the clock tree, the firmware table, and the common board that joins them to the graphics, sound and motion chips (ADR-0053, amended 2027-01-01). |
| `top-machine-psx` | machine | assembly on the kernel: scheduling, state, session hooks, video and audio out, media and peripheral attachment. |

Pattern sources: `top-v810` for a CPU crate that depends only on `top-state`;
`top-a8` and `top-machine-a8` for the family and machine split; the kernel
public API plan and ADR-0041 for the assembly and for pluggable parts.

Integration (the workspace member list, `DomainId`, the `top-systems` facade,
schemas, locales, the arch lint table, the desktop) is a separate step with
numbers the guardian assigns.

## 3. Foundations needed from the shared architecture

Each is marked KERNEL-GAP: the PlayStation cannot be complete without it, and
it is not PlayStation work.

| # | KERNEL-GAP | Needed by | Until it exists |
|---|---|---|---|
| KG1 | **Peripheral tree.** Controllers and memory cards as pluggable parts with nested ports (multitap → pads and cards), per-part state and hot swap. | P-tickets | two pad slots and two card slots fixed in the machine |
| KG2 | **Deterministic worker threads** for an exact software rasteriser outside the determinism boundary: the result may not depend on which thread finishes first, and savestates must see a settled frame buffer. | V12 | single-threaded rasteriser |
| KG3 | **Block-timed CPU execution** beside the exact interpreter: a kernel contract for running a block of instructions up to the next device event, with the exact interpreter as the oracle. | Q1–Q3 | Exact profile only |
| KG4 | **CD media contract extensions**: XA sector classification, sidecar subchannel merged at import with evidence, lead-in properties (licence), disc sets with a lid action. | D-tickets, F2 | single disc, synthesised subchannel, no protected titles |
| KG5 | **Video contract**: interlaced fields, 24-bit read-out, resolution changes inside a frame, and a beam-position query for light guns. | V13–V15, P8 | progressive 15-bit output |
| KG6 | **Input contract**: analog sticks, pointer devices, and output from the machine to the host controller (vibration). | P3–P7 | digital pad only |
| KG7 | **Writable media as a difference file**: what the console writes to a memory card goes to a file of its own; the user's original is never altered. *Amended 2026-12-24 (ADR-0070 §2.6):* a card is imported into a file of its own and needs no difference file; the original is still never altered. | P9, P10 | card held in the savestate only |
| KG8 | **Firmware assistant and game facts**: one place that says which image is missing for which region, and per-disc facts (needs subchannel, belongs to a disc set, needs the analog pad). | F1, U-tickets | a plain error message |
| KG9 | **Draw list for a triangle GPU** (ADR-0044): confirm that the contract carries textured triangles whose textures live in the same frame buffer they draw into. | V16 | no enhanced rendering |
| KG10 | **Serial link between two machines** through the bench (ADR-0040). | P11 | port present, nothing attached |

## 4. Work breakdown

Sizes: S = one sitting, M = a few sittings, L = a long piece that should be
cut again when it starts. "After" names the tickets that must be merged first.
Tickets inside a group can run in parallel unless "after" says otherwise.
113 tickets, W1 to W5 not counted.

### 4.0 Workspace entry

The five skeleton crates were written without a compiler. Each one enters the
workspace when it compiles, passes clippy and has unit tests: W1 `top-r3000`,
W2 `top-gte`, W3 `top-psx`, W4 `top-mdec`, W5 `top-psx-cdc`. The first ticket
of each crate (C1, G1, B1, M1, D1) waits for its entry. The chip crates depend
on `top-state` only, so no ticket of one chip waits for another chip.

### 4.1 Processor (`top-r3000`)

| ID | Ticket | Size | After |
|---|---|---|---|
| C1 | Crate skeleton: instruction word fields, decode table for every MIPS I encoding, register file, coprocessor interface trait | M | — |
| C2 | Integer semantics: arithmetic, logic, shifts, set-on-less-than, with overflow traps | M | C1 |
| C3 | Branches and jumps with the delay slot; exception in a slot (CAUSE.BD, EPC) | M | C1 |
| C4 | Loads and stores with the load delay; `LWL` / `LWR` / `SWL` / `SWR`; alignment faults | M | C1 |
| C5 | Multiply and divide with HI / LO, the result rules for division by zero and overflow, and operand-dependent timing | S | C2 |
| C6 | Coprocessor 0: SR, CAUSE, EPC, BadVaddr, PRID, the breakpoint registers, `RFE`, exception entry and vectors | M | C1 |
| C7 | Instruction cache: lines, tags, refill, KSEG1 bypass, isolation, tag-test mode, the cache control register | M | C4, C6 |
| C8 | Interrupt sampling and the external line; software interrupts | S | C6 |
| C9 | Bus interface: request, wait and completion, so the board owns time; bus errors | M | C4 |
| C10 | State: snapshot type, reset state, behaviour revision | S | C2–C9 |
| C11 | Disassembler with the firmware's register names | S | C1 |
| C12 | Vectors: a loader for the SingleStepTests `r3000` set (single-source, by hash) and our own cases written from the manual for what that set does not cover | M | C10 |

### 4.2 Geometry engine (`top-gte`)

| ID | Ticket | Size | After |
|---|---|---|---|
| G1 | Registers with their read and write forms (sign extension, FIFOs, IRGB / ORGB, LZCS / LZCR) | M | — |
| G2 | Arithmetic core: 44-bit accumulators, saturation and every FLAG bit | M | G1 |
| G3 | Division: the reciprocal table and the overflow clamp | S | G2 |
| G4 | Commands: RTPS, RTPT, NCLIP, AVSZ3, AVSZ4, MVMVA, SQR, OP | M | G2, G3 |
| G5 | Commands: the colour and light group (NCS, NCT, NCCS, NCCT, NCDS, NCDT, CC, CDP, DPCS, DPCT, DCPL, INTPL, GPF, GPL) | M | G2 |
| G6 | Cycle counts, state, and vectors computed from the documented formulas | S | G4, G5 |

### 4.3 Bus and board (`top-psx`)

| ID | Ticket | Size | After |
|---|---|---|---|
| B1 | Memory map and bus decode with the segment mirrors, RAM size register, open-bus values | M | — |
| B2 | Memory control registers and the wait model per region (U-4501) | M | B1 |
| B3 | Interrupt controller (`I_STAT`, `I_MASK`) | S | B1 |
| B4 | DMA: registers, the three modes, chopping, priorities, the interrupt register | M | B1, B3 |
| B5 | DMA channel 6 (ordering-table clear) and per-channel word timing | S | B4 |
| B6 | Timers with the three sources, the blanking gates and the mode-register flags | M | B3 |
| B7 | Clock tree and console profiles (model, region, GPU generation, firmware, ports present) | M | B1 |
| B8 | Expansion regions: parallel-port connector, debug serial chip, POST register | S | B1 |
| B9 | Serial port (UART) registers with nothing attached | S | B3 |
| B10 | Firmware table by SHA-1 and the ROM region | S | B7 |

### 4.4 Graphics (`top-psx-gpu`)

| ID | Ticket | Size | After |
|---|---|---|---|
| V1 | GP0 / GP1 decode, command lengths, the FIFO, GPUSTAT | M | — |
| V2 | VRAM, fill, the three copies, mask-bit rules, wrap at the edges | M | V1 |
| V3 | Rasteriser: flat triangles with the fill rule and size limits | M | V2 |
| V4 | Gouraud interpolation and dithering | M | V3 |
| V5 | Texturing: the three depths, colour tables, pages, texture window, modulation | M | V3 |
| V6 | Semi-transparency, the four modes, per-texel flag | S | V5 |
| V7 | Quads as two triangles with the documented vertex order | S | V3 |
| V8 | Rectangles and sprites, flipping | S | V5 |
| V9 | Lines and polylines | M | V4 |
| V10 | Drawing area, offset, and the environment commands | S | V1 |
| V11 | Drawing time model and the ready bits (D6) | M | V3–V9 |
| V12 | Worker threads for the rasteriser (KG2) | L | V11 |
| V13 | Display: ranges, dot-clock modes, 15-bit and 24-bit read-out | M | V2, B7 |
| V14 | Interlace, the field bit, vertical blank interrupt, line counter | M | V13 |
| V15 | Early-GPU profile (D15) | M | V3–V9 |
| V16 | Draw-list emission (ADR-0044, KG9) | M | V3–V9 |
| V17 | Our own test programs for fill rules and blending, with expected images produced by the exact rasteriser and checked against published hardware photographs where they exist | M | V9 |

### 4.5 Sound (`top-psx-spu`)

| ID | Ticket | Size | After |
|---|---|---|---|
| S1 | Registers, sound RAM, transfer FIFO, DMA, the status register | M | — |
| S2 | ADPCM decode with loop flags and the repeat address | S | S1 |
| S3 | Pitch counter and Gaussian interpolation | S | S2 |
| S4 | Envelope generator and volume sweep | M | S2 |
| S5 | Noise and pitch modulation | S | S3 |
| S6 | Reverb with its work area | M | S3 |
| S7 | CD and external inputs, capture buffers | S | S6, D9 |
| S8 | IRQ address and key-on / key-off / end flags timing | S | S2 |
| S9 | Audio out to `top-audio` | S | S6 |

### 4.6 CD-ROM (`top-psx-cdc`)

| ID | Ticket | Size | After |
|---|---|---|---|
| D1 | Register banks, FIFOs, interrupt flags | M | — |
| D2 | Command state machine with first and second responses and their delays | M | D1 |
| D3 | Status, mode and the simple commands (GetStat, SetMode, GetParam, Mute, Demute, Init, Reset) | S | D2 |
| D4 | Drive mechanics: motor, spin-up, speed change, lid | M | D2 |
| D5 | Seek (SetLoc, SeekL, SeekP) with the time model of the reference (U-4540) | M | D4 |
| D6 | Data read (ReadN, ReadS), sector buffer, DMA channel 3, overrun | M | D5, B4 |
| D7 | Table of contents and position (GetTN, GetTD, GetLocL, GetLocP, ReadTOC, SetSession, GetQ) | M | D5 |
| D8 | Audio play (Play, Forward, Backward), report mode, end of track | M | D5 |
| D9 | XA: filter, ADPCM decode, resampling, the volume matrix | M | D6 |
| D10 | GetID and the licence report (D9 of §1) | S | D3, D12 |
| D11 | Test command sub-functions and the unlock sequence, per sub-CPU version (U-4541) | S | D3 |
| D12 | `top-disc`: XA sector kinds and lead-in properties (KG4) | M | — |
| D13 | Importer: SBI and LSD sidecars merged into subcode with evidence (KG4) | M | D12 |
| D14 | Disc sets and the swap action (KG4) | M | D4 |

### 4.7 Motion decoder (`top-mdec`)

| ID | Ticket | Size | After |
|---|---|---|---|
| M1 | Command state machine, status, both DMA directions | M | — |
| M2 | Run-length decode, dequantisation, inverse transform | M | M1 |
| M3 | Colour conversion and the four output depths | S | M2 |

### 4.8 Controllers and memory cards (`top-psx`)

| ID | Ticket | Size | After |
|---|---|---|---|
| P1 | Controller port: registers, baud timer, select, acknowledge and interrupt 7 | M | B3 |
| P2 | Digital pad | S | P1 |
| P3 | Analog pad: three modes, configuration commands, vibration (KG6) | M | P2 |
| P4 | Mouse (KG6) | S | P2 |
| P5 | Twist controller (KG6) | S | P2 |
| P6 | Analog joystick (KG6) | S | P3 |
| P7 | Multitap (KG1) | M | P2, P9 |
| P8 | Light guns, both types (KG5) | M | P2, V14 |
| P9 | Memory card: protocol, flag byte, checksum | M | P1 |
| P10 | Memory card files: import common formats into independent units (amended KG7, ADR-0070 §2.6) | M | P9 |
| P11 | Serial link between two consoles (KG10) | M | B9 |
| P12 | Parts in the peripheral tree (KG1) | M | P2, P9 |

#### P10. Importing a memory card

```sh
top-run --psx --import-card "old card.gme" --saves saves
```

Use the folder that holds your saves. The command creates a new
`psx-card-<id>.mcr` there and prints `psx card=<id>`. Choose that card in
either slot. Each import gets its own id, even from the same source. The
original can be moved away afterwards. Import runs without a console or
firmware and leaves the default cards and slot settings alone.

Supply a complete 128 KiB card, raw (including MCR and MCD) or in a Virtual
Game Station (MEM), PlayStation Magazine (PSX) or DexDrive (GME) file.
Recognition uses signatures and lengths. The card must start with `MC` or be
entirely zero. The importer keeps every frame as supplied, including damaged
directory entries. It discards wrapper comments and refuses single saves,
shortened cards and trailing data. The desktop's own importer accepts raw
cards only.

### 4.9 Firmware and machine (`top-machine-psx`)

| ID | Ticket | Size | After |
|---|---|---|---|
| A1 | Machine skeleton on the kernel: components, scheduling of CPU and devices on the tick grid | L | C10, B1–B7 |
| A2 | State: chunks per chip, memory blocks for RAM, VRAM, sound RAM | M | A1 |
| A3 | Firmware start with a retail image to the shell screen | M | A1, V14, S9, D3, P1 |
| A4 | First disc start to a title screen | M | A3, D6, D10 |
| A5 | Video and audio out through the session | M | A1 |
| A6 | Region and model selection from disc and firmware | S | B10, D10 |
| F1 | Firmware assistant entries (KG8) | S | B10 |
| F2 | Game facts: subchannel needed, disc sets, analog pad (KG8) | M | D13, D14 |
| F3 | OpenBIOS survey: run a published build as a black box, record what starts, and put the question of shipping it to the owner | M | A4 |

### 4.10 Debugger and desktop

| ID | Ticket | Size | After |
|---|---|---|---|
| X1 | Family extension (`debug/family/psx.rs`): registers of CPU, COP0 and GTE, memory regions | M | A1 |
| X2 | Disassembly, breakpoints, watchpoints, trace | M | X1, C11 |
| X3 | Kernel call trace as an observer (names from documentation; observes, never intercepts) and the firmware's text output | M | X2 |
| X4 | VRAM viewer with texture-page and colour-table overlays; GPU command log per frame | M | X1, V10 |
| X5 | SPU voice viewer and sound RAM | S | X1, S4 |
| X6 | CD-ROM command and interrupt log, sector viewer with subheader | S | X1, D6 |
| X7 | Memory card browser (directory, icons, export) | M | P10 |
| X8 | Executable and symbol loading for homebrew | M | X2 |
| U1 | Library entry, system page, firmware and region settings | M | A4 |
| U2 | Controller and memory card panel using the peripheral tree | M | P12 |
| U3 | Disc swap and lid action in the desktop | S | D14 |
| U4 | Cheats and RetroAchievements memory description | S | A4 |
| U5 | Headless runner and capture for automated comparison | S | A5 |

#### U5. Comparing headless runs

Run the same inputs twice and compare the logs. The second run below also
saves a picture every 30 fields and all the sound.

```sh
top-run --psx game.cue 600 --bios-dir bios --pad 300:1:start --pad 304:1: > first.log
top-run --psx game.cue 600 --bios-dir bios --pad 300:1:start --pad 304:1: --capture shots --every 30 > second.log
diff first.log second.log
```

Use one disc or `--empty`. The console follows the disc's licence and defaults
to North America. Override it with `--region japan|usa|europe`. Use `--bios FILE`
to select a particular image. Both firmware options require a known image for
the region. The two memory cards start fresh and are never saved to disk.

Fields count from zero. Before a field, `--exe FIELD FILE` can load a homebrew
`PS-X EXE` through the debugger once. Allow enough fields for the firmware to
initialise RAM and any kernel services the program needs. Each `--pad` sets
all buttons on port 1 or 2 until the next change on that port. Join names
with `+` or leave the list empty to release all buttons. Names are `up`, `down`,
`left`, `right`, `triangle`, `circle`, `cross`, `square`, `l1`, `r1`, `l2`, `r2`,
`select` and `start`.

The log gives media identities, ticks per second and a row per field with
its tick range, parity, picture size, PCM range and canonical VID2 and AUD1
digests. Require a successful exit and the final machine hash before comparing.
An interrupted run can leave partial files. `--capture` creates a new directory
and refuses an existing one. Pictures are native fields (`field-000000.ppm`
and so on), starting at zero and defaulting to every field. `audio.s16le`
holds interleaved left and right signed 16-bit samples at 48 kHz, little-endian.
The byte offset of each field is four times its `first` value.

### 4.11 Speed and proof

| ID | Ticket | Size | After |
|---|---|---|---|
| Q1 | Measure the exact interpreter and name the hot paths | S | A4 |
| Q2 | Block-timed CPU engine (KG3) | L | Q1 |
| Q3 | Play profile and its parity run against Exact | M | Q2 |
| Q4 | Device catch-up scheduling (GPU, SPU, timers) | M | Q1 |
| T1 | Reference row in the clean-room policy and the family ADR | S | — |
| T2 | Comparison harness against the reference emulator through its command line | M | U5 |
| T3 | Third-party test programs by hash: runner and expected results | M | U5 |
| T4 | General check of everything written without a build | L | all skeleton work |

## 5. Order

1. CPU (C1–C12), then GTE (G1–G6), then the bus and DMA structures (B1–B10).
   These need no foundation and are the skeleton phase of this run.
2. GPU decode and VRAM (V1, V2, V10), SPU registers (S1), CD-ROM registers
   (D1), controller port (P1): enough for the firmware to start.
3. A1–A3: the shell screen. First visible milestone.
4. D2–D8, D12: a disc starts (A4). Second milestone.
5. The rest of the GPU, SPU, MDEC and peripherals in parallel.
6. Debugger and desktop, then speed.

### 5.1 Firmware drawing list (V11, #4301)

North American firmware 3.0 (SHA-1
`0555c6fae8906f3f09baf5988f00e55f88e9f30b`) reached the diamond logo
and sound on 2026-12-25. With or without a disc, channel 2 then stayed
busy at address zero. The firmware rewrites the tail of a long drawing
list while the chip draws the background. Instant drawing allowed DMA
to read an unfinished link.

The regression `a_list_waits_for_drawing_before_fetching_a_rewritten_link`
uses a synthetic list. It checks both sides of the last drawing clock and
the distinction between the last word arriving and its draw finishing.
The timing contract is in `top-psx-gpu`, notes 26–28, and
`top_psx::board`, note 9. The costs follow D6. Measurements on the two
GPU generations are still open (U-4521, U-4524).

For the retail check, set `PSX_BIOS` to that firmware and run the ignored
`retail_logo_list_completes` test of `top-runtime` with output enabled.
Repeat with `PSX_DISC` set to a North American disc. The test observes
the DMA address and completed list lengths for twelve emulated seconds.
It checks the specific hang. Confirming the shell (A3) and game entry
(A4) needs separate evidence.

## 6. Execution profiles

- **Exact.** One instruction at a time; the bus waits of §1.1; devices advance
  on the tick grid at every access that can observe them. The reference for
  every comparison, savestate parity, and Hardcore, Ranked, and Verify
  integrity claims.
- **Play.** **Authorized and mandatory after Q1.** On 2026-12-28 Shiki
  (Intel N100, logical CPU 3, commit `ddefeac16`) measured headless
  `top-bench psx` (320 × 240 progressive NTSC, R3000A I-cache, GTE, DMA2
  Gouraud + textured semi-transparent rasterizer, 4-voice SPU + reverb) at
  44.96–45.58 ms/field (0.37× real time, 269.0%–272.7% of the 16.715 ms
  field budget, 31.95B host instructions/emulated second, ~943 host
  instructions per emulated system clock; see
  [docs/tools/top-bench.md](../../tools/top-bench.md)). The dominant hot
  paths are per-instruction device stepping/arbitration (`Q4`), per-instruction
  R3000A decode/bus translation (`Q2`, KG3), per-pixel software rasterizer
  dispatch (`V12`, KG2), and unconditional 24-voice SPU + 39-tap reverb
  stepping (`Q4`). Play (`Q2` + `Q4` + `Q3`) is governed by
  [docs/process/FAST-PATHS.md](../../process/FAST-PATHS.md) and offered only
  after passing its parity run against Exact (`Q3`). Until then the console
  has one profile.

## 7. Risks

1. **Exactness and speed of the rasteriser at once.** The frame buffer is
   guest-visible, so every dot is contract; and a 640 × 480 interlaced title
   draws a great deal. Worker threads (KG2) are the answer, and they are a
   foundation that does not exist yet.
2. **CD-ROM timing.** Seek time and sub-CPU differences are the least
   documented part (U-4540, U-4541), and titles are sensitive to them. The
   reference emulator's model is adopted as the contract, which makes its
   choice (D2) matter.
3. **Interpreter speed.** Confirmed by Q1 (2026-12-28, Shiki Intel N100 CPU 3,
   commit `ddefeac16`): Exact ran at 44.96–45.58 ms/field (0.37× real time,
   31.95B host instructions/emulated second) headlessly on `top-bench psx`.
   Play (`Q2` block-timed engine under KG3 + `Q4` device catch-up + `Q3`
   Exact parity) is therefore mandatory rather than optional (see §6 and
   [docs/tools/top-bench.md](../../tools/top-bench.md)).
4. **A high bar.** Current emulators of this console are very good; a result
   below them is visible to every user.
5. **Code written without a compiler** in this run: the skeleton will need a
   correction pass (T4) before anything builds on it.
