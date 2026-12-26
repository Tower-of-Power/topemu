# Sega Saturn: plan

Status: first milestone open. The epic is
[#2847](https://github.com/Tower-of-Power/topemu/issues/2847); the tickets of
milestone 1 that wait for no kernel gap have issues under it. The plan follows
[the research page](README.md).

## Goal and scope

A Sega Saturn family for TopEmu: all console models and regions, discs, the
cartridge slot parts that games need, the common controllers, an Exact
profile that is the reference and a Play profile that reaches full speed on a
desktop.

Out of scope at first, each a later ticket group: the Video CD (MPEG) card,
the modems, the floppy drive, the link cable, the 31 kHz monitor modes, the
keyboard. Out of scope for good under the owner's consoles-only rule: the
arcade board built from the same chips (the chip crates do not prevent it).

## Decisions

| # | Decision | Alternative rejected, and why |
|---|---|---|
| D1 | The contract reference is Mednafen's Saturn module; the second reference and divergence arbiter is Ymir; the FPGA core is timing evidence. Any source may be read and whoever reads may implement; no code is ever copied. | Kronos / Yabause as the reference: oriented to speed and hardware rendering. MAME: incomplete for this machine. |
| D2 | Both main processors are `top-sh7604`, unchanged in behaviour. The clock period becomes a parameter with today's constant as its default. | A Saturn copy of the SH-2: two cores to keep exact, and the speed work of today would be lost. |
| D3 | **Replaced by [ADR-0056](../../adr/0056-saturn-family.md) §2: one domain at a fixed rate.** Original text: Time: one system-clock domain in which an SH-2 clock is a fixed number of ticks and whose rate changes at a clock change; the audio (22.5792 MHz) and CD domains are separate and related by exact rationals. | One tick fine enough for every clock: the common rate of the video clocks and the audio crystal does not fit comfortably in 64 bits per session. |
| D4 | One CPU bus with three possible owners (master SH-2, slave SH-2, SCU DMA) and explicit grant. Exact accounts every hand-over. | Two independent processor buses with a fixed interleave quantum: that is the Play engine, not the reference. |
| D5 | VDP1 is an exact software rasteriser written from the specification, command by command, with a time budget per command. Its pixel results are part of the deterministic state. Worker threads may compute the same pixels earlier; they never change them. | GPU drawing first: cannot reproduce forward mapping, double writes and the mesh rule; it comes later and must match (owner decision). |
| D6 | VDP2 is a line renderer: register state latched per line, a full line composed at H-blank-in, including the VDP1 layer, priority and colour calculation. | A per-dot renderer: no documented mid-line effect justifies its cost at first; the latch model leaves room for it. |
| D7 | The CD block is modelled at its command interface (registers, commands, selector, file system, status reports, authentication result) on top of `top-disc`, with timing taken from the reference. A low-level block (SH7034, interface chip, drive protocol, mask ROM) is a later optional part behind the same host registers. | Low-level first: needs a second firmware image nobody ships, a new processor variant and the undocumented drive protocol, and costs speed, for behaviour the command model already reaches. |
| D8 | The SMPC is modelled by command, with documented durations and the peripheral protocol at byte level. | Emulating the 4-bit microcontroller: its program is not public. |
| D9 | The SCSP is exact per output sample (44.1 kHz), slots and DSP in their documented order; the 68EC000 is `top-m68000` in the audio domain. | A cycle-level SCSP: no documented behaviour needs it. |
| D10 | Cartridge slot parts live in `top-cart` under a `saturn` module and plug in through the connection model of ADR-0041. The internal backup RAM belongs to the board. | Cartridges inside the family crate: not pluggable, against the owner's parts rule. |
| D11 | The boot ROM is required, identified by SHA-1 per region group. No high-level boot in any profile. | A high-level boot path: not hardware, and a second boot behaviour to maintain. |
| D12 | Region is a property of the console profile (SMPC area code and video standard). Choosing it from the disc's area symbols is a host convenience on top. | Region patching inside the core. |
| D13 | Controllers are parts that speak the SMPC peripheral protocol; the multitap is a part that hosts parts; the light gun uses the direct port mode and the counter latch. | A fixed table of controllers in the SMPC model. |
| D14 | Exact runs the SH-2 pair interleaved on bus events, as on the 32X. Play is block-timed: each processor runs a block until its next access to a shared device or a deadline, with the quiet-loop detection being built today. Exact stays the reference for every difference. | Play only: forbidden by the owner's rule. |
| D15 | The SCU DSP is an interpreter driven by the manual's instruction tables, one instruction per DSP clock, in step with the bus. | A translator: 256 words of program do not need it. |
| D16 | Savestate identity (machine tag, chunk tags, domain id) is assigned by the guardian at integration; the skeleton declares state structures without registering them. | Picking numbers now: the parallel plans collide (see the reservation ledger). |
| D17 | Debugger support is a family extension (`top-host-api/src/debug/family/saturn.rs`): two SH-2 views, the 68000 view, SCU DSP, VDP1 command list, VDP2 layers, SCSP slots, CD block log. | Methods on the shared probe. |
| D18 | Test programs for the SCU DSP and the SCSP DSP are written by us from the manuals; third-party suites are used only where the licence allows and never committed. | Depending only on third-party suites: two of the three have unverified licences. |

## Crate map

| Crate | Layer | Contents | State |
|---|---|---|---|
| `top-sh7604` | chip | Existing. Additive changes only (group SH). | exists |
| `top-m68000` | chip | Existing. | exists |
| `top-scu` | chip | Interrupt controller, three DMA levels, timers, the DSP (`dsp` module: decode table, interpreter), A-bus settings. | new |
| `top-smpc` | chip | Registers, command model, INTBACK, RTC, peripheral protocol, direct port mode. | new |
| `top-vdp1` | chip | Registers, command table decode, rasteriser, frame buffers, erase and change. | new |
| `top-vdp2` | chip | Registers, VRAM cycle patterns, scroll and rotation planes, windows, priority, colour calculation, sprite layer, output. | new |
| `top-scsp` | chip | Slots, envelope, LFO, FM, mixer, DSP, timers, interrupts, MIDI stub. | new |
| `top-cdblock` | chip | Host registers, command model, selector, file system layer, drive timing, on `top-disc`. | new |
| `top-cart` (`saturn` module) | shared | Backup RAM, extended RAM 1 MiB and 4 MiB, ROM cartridges. | new module |
| `top-saturn` | family | Board: memory decode, clock generator, CPU bus arbitration, A-bus / B-bus routing, internal backup RAM, controllers and multitap, console profiles and regions, timing constants. | new |
| `top-machine-saturn` | machine | Assembly, run loops (Exact, Play), session, state, video and audio output, input. | new |
| `top-sh7034` | chip | Only with the low-level CD block (later). Shares the instruction core of `top-sh7604`. | later |

Dependencies follow the lint: chip crates depend on foundation crates only;
`top-saturn` on the chip crates and `top-cart`; `top-machine-saturn` on all
of them and on `top-core`.

## Foundations needed from the shared architecture

Each is marked KERNEL-GAP and is a question for the architecture guardian
before the ticket that depends on it starts.

| # | KERNEL-GAP | Needed by | Note |
|---|---|---|---|
| G1 | **N masters on one bus with arbitration.** A bus on which several owners request, one is granted, and the others' cycles wait, with the hand-over cost as a board property. | D4; tickets BRD-04, SCU-07 | The 32X composition gives each SH-2 its own port; the Mega Drive tower has one master plus DMA. |
| G2 | Closed by ADR-0056 §2. **A domain whose rate changes at run time.** The system clock switches between two rates on an SMPC command; conversions to the audio and CD domains must change at an exact instant and survive a savestate. | D3; tickets K-02, SMPC-06 | ADR-0002 fixes rates per composition today. |
| G3 | Closed by the note of 2026-12-24 in ADR-0056 §2: the board converts, and the crate does not change. **The clock period of `top-sh7604` as a parameter.** `top_time::SH2_TICKS` is a global constant used by the fold, the Play engine, the DMAC and the peripherals. | D2; tickets SH-01, SH-02 | Must be additive and land with the owner of today's speed work. |
| G4 | **An exact software rasteriser on worker threads outside the determinism boundary.** A contract for work whose result is deterministic but computed early on other threads, with a join point the core controls. | D5; tickets V1-12, V2-20 | Shared with every later 3D system. |
| G5 | **Pluggable cartridge and memory parts for a new family.** The ADR-0041 connection model beyond the Mega Drive tower: a slot on the A-bus that takes a part with its own state and save data. | D10; tickets CART-01..05 | |
| G6 | **Block-timed execution for the SH-2 pair.** A Play scheduler contract for two processors plus device deadlines, with Exact as the reference and a lockstep comparison between them. | D14; tickets PERF-01..04 | Extends today's quiet-loop work. |
| G7 | **Nested input parts.** A controller port part that hosts up to six parts, giving twelve players. | D13; ticket PAD-06 | |
| G8 | **A seeded real-time clock.** The SMPC RTC must be deterministic: a start value in the session and time that advances with emulated time. | ticket SMPC-05 | Other families with clocks need the same rule; reuse it if it exists. |
| G9 | **Disc drive model above `top-disc`.** Double-speed streaming, seek timing and subcode delivery as a shared drive part, so the Saturn, and later families, do not each write one. | D7; tickets CDB-02, CDB-03 | Check what the Mega CD and Neo Geo CD work already shares. |

## Execution profiles

- **Exact** (reference): both SH-2s through the existing fold, interleaved at
  every bus cycle that reaches a shared device; SCU DMA and DSP stepped with
  the bus; VDP1 command timing by budget; VDP2 per line; SCSP per sample; CD
  block per sector and per report.
- **Play**: block-timed SH-2 pair (G6), SCU DSP run in bursts to its next bus
  access, VDP1 drawing and VDP2 line composition on worker threads (G4), the
  same SCSP and CD block. Every difference from Exact is a defect or a
  registered hack.

## Work breakdown

Sizes: S up to half a day, M up to two days, L up to a week, XL more (must be
split when it starts). "Dep" names the tickets that must be merged first.
175 tickets (the guardian's estimate was 120 to 150; the difference is the research, test and desktop groups).

### R: research (documentation and reference reading)

Whoever reads a reference may also implement from it; code is never copied or
transliterated ([knowledge policy](../../process/CLEAN-ROOM.md)).

| Id | Ticket | Size | Dep |
|---|---|---|---|
| R-01 | Page-level citations for the research page; verify part numbers and peripheral identifiers | M | |
| R-02 | Boot ROM census: versions, region groups, SHA-1 rows in the BIOS manifest from owner-supplied files | S | |
| R-03 | Reference reading: system timing (blanking flags, interrupt dots, clock change) to settle U-4800, U-4802, U-4851 | L | R-01 |
| R-04 | Reference reading: bus costs and hand-over (U-4803, U-4804, U-4831) | L | R-01 |
| R-05 | Reference reading: VDP1 rasterisation rules and timing (U-4810..U-4812) | L | R-01 |
| R-06 | Reference reading: VDP2 cycle patterns, latching and colour calculation corner cases (U-4820, U-4821) | L | R-01 |
| R-07 | Reference reading: SCU DMA and DSP (U-4830, U-4832) | M | R-01 |
| R-08 | Reference reading: SCSP tables and DSP (U-4840..U-4843) | L | R-01 |
| R-09 | Reference reading: SMPC durations and peripheral identifiers (U-4850) | M | R-01 |
| R-10 | Reference reading: CD block timing and the status report (U-4860..U-4863) | L | R-01 |
| R-11 | Test program census with licences verified; fetch recipe per suite | M | |
| R-12 | Cartridge census: identification bytes, mapping, save formats | S | R-01 |

### K: kernel and shared foundations

| Id | Ticket | Size | Dep |
|---|---|---|---|
| K-01 | ADR: the Saturn family (crates, domains, tags) | M | R-01 |
| K-02 | G2: a domain with a run-time rate change | L | K-01 |
| K-03 | G1: multi-master bus arbitration contract | L | K-01 |
| K-04 | G4: worker-thread contract for deterministic rendering | L | K-01 |
| K-05 | G5: slot connection for a new family | M | K-01 |
| K-06 | G7: nested input parts | M | K-01 |
| K-07 | G8: seeded real-time clock rule | S | K-01 |
| K-08 | G9: shared disc drive part | L | K-01 |
| K-09 | Integration: workspace members, domain id, machine tag, schema lock files, lint tables | M | K-01 |

### SH: `top-sh7604`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| SH-01 | Not needed (note in ADR-0056 §2). G3: clock period as a parameter in the fold and peripherals | L | K-02 |
| SH-02 | Not needed (note in ADR-0056 §2). G3 in the Play engine and its quiet-loop detection | M | SH-01 |
| SH-03 | Mode pin level for the BCR1 master / slave bit | S | |
| SH-04 | External vector fetch: prove with tests, settle against the 32X unknown | M | |
| SH-05 | Bus request / grant from a peer: stall and resume a cycle from outside | M | K-03 |
| SH-06 | Clock change and slave stop: reset and standby retention table tests | M | SH-01 |
| SH-07 | Saturn bus cost table as a board property (SDRAM line fill, 16-bit side) | M | R-04 |
| SH-08 | Lockstep fixtures for a two-processor shared bus | L | SH-05 |

### SCU: `top-scu`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| SCU-01 | Skeleton: registers, state, DSP instruction table | M | |
| SCU-02 | Interrupt controller: sources, mask, status, priority, external vector supply | M | SCU-01 |
| SCU-03 | A-bus interrupts and acknowledge | S | SCU-02 |
| SCU-04 | Timer 0 and timer 1 | M | SCU-02 |
| SCU-05 | DMA direct mode, three levels, start factors | L | SCU-01 |
| SCU-06 | DMA indirect mode and address update rules | M | SCU-05 |
| SCU-07 | DMA bus ownership and CPU stall; illegal setups | M | SCU-05, K-03, R-07 |
| SCU-08 | DSP interpreter: operation commands, flags | L | SCU-01 |
| SCU-09 | DSP: load immediate, jump, loop, end, program control port | M | SCU-08 |
| SCU-10 | DSP: DMA instruction and bus access | M | SCU-08, SCU-05 |
| SCU-11 | DSP single-step vectors written from the manual | M | SCU-08 |
| SCU-12 | A-bus settings, refresh, version register, SDRAM select | S | SCU-01 |
| SCU-13 | Savestate and reset (power-on, SMPC reset, clock change) | S | SCU-02 |

### SMPC: `top-smpc`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| SMPC-01 | Skeleton: registers, commands, state | M | |
| SMPC-02 | Command engine: busy flag, durations, results | M | SMPC-01 |
| SMPC-03 | Processor and subsystem control: master, slave, sound, CD on and off; system reset; NMI request; reset button enable | M | SMPC-02 |
| SMPC-04 | INTBACK: status block, continue / break, optimisation flags | L | SMPC-02 |
| SMPC-05 | RTC, SETTIME, battery-kept memory (SETSMEM) | M | SMPC-02, K-07 |
| SMPC-06 | Clock change commands | M | SMPC-03, K-02 |
| SMPC-07 | Peripheral protocol engine (three-wire handshake and clocked modes) | L | SMPC-04 |
| SMPC-08 | Direct port mode: PDR, DDR, IOSEL, external latch | M | SMPC-01 |
| SMPC-09 | Area code and system flags from the console profile | S | SMPC-04 |
| SMPC-10 | Savestate and reset | S | SMPC-02 |

### V1: `top-vdp1`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| V1-01 | Skeleton: registers, command table, state | M | |
| V1-02 | Command list walk: link modes, call and return, end, skip | M | V1-01 |
| V1-03 | Clipping and local coordinates | S | V1-02 |
| V1-04 | Normal sprite: colour modes, end codes, transparency, flips | L | V1-02 |
| V1-05 | Scaled sprite: zoom points, high-speed shrink | M | V1-04 |
| V1-06 | Line and polyline | M | V1-02 |
| V1-07 | Distorted sprite: forward mapping, anti-aliasing step | L | V1-04, V1-06, R-05 |
| V1-08 | Polygon | M | V1-07 |
| V1-09 | Colour calculation: shadow, half luminance, half transparency, Gouraud | L | V1-04 |
| V1-10 | Mesh, MSB-on, pre-clipping, user clipping modes | M | V1-04 |
| V1-11 | Frame buffer shapes, erase, change modes, plot trigger, status registers | L | V1-01 |
| V1-12 | Drawing time budget, draw-end interrupt, overrun behaviour | L | V1-11, R-05 |
| V1-13 | High resolution and rotation frame buffers, 8-bit pixels | M | V1-11 |
| V1-14 | Double interlace drawing | M | V1-11 |
| V1-15 | Worker-thread drawing with identical results | L | V1-12, K-04 |
| V1-16 | Savestate and reset | S | V1-11 |
| V1-17 | Rasteriser test vectors written from the specification | L | V1-08 |

### V2: `top-vdp2`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| V2-01 | Skeleton: registers, state | M | |
| V2-02 | Raster timing: counters, flags, interrupts out, NTSC and PAL, resolutions | L | V2-01, R-03 |
| V2-03 | VRAM, colour RAM modes, register latching model | M | V2-01 |
| V2-04 | VRAM cycle patterns: decode and legality | L | V2-03, R-06 |
| V2-05 | Cell scroll planes: pattern name formats, plane and map sizes | L | V2-03 |
| V2-06 | Character formats: 16 to 16M colours, flips, special function bits | M | V2-05 |
| V2-07 | Bitmap planes | M | V2-03 |
| V2-08 | Scroll, zoom and reduction limits for NBG0 / NBG1 | M | V2-05 |
| V2-09 | Line scroll, line zoom, vertical cell scroll | L | V2-08 |
| V2-10 | Mosaic | S | V2-05 |
| V2-11 | Rotation parameter tables and the RBG0 plane | XL | V2-05 |
| V2-12 | Coefficient tables, per line and per dot; screen-over modes | L | V2-11 |
| V2-13 | RBG1 and two-parameter switching by window or coefficient | L | V2-12 |
| V2-14 | Windows: two rectangles, line windows, sprite window, logic | L | V2-05 |
| V2-15 | Sprite layer: the sixteen pixel formats, mixed RGB | L | V2-03, V1-11 |
| V2-16 | Priority and special priority | M | V2-15 |
| V2-17 | Colour calculation: ratio, additive, extended, gradation | XL | V2-16 |
| V2-18 | Colour offset, shadow, line colour screen, back screen | M | V2-16 |
| V2-19 | Interlace modes and high resolution output | M | V2-02 |
| V2-20 | Worker-thread line composition with identical results | L | V2-17, K-04 |
| V2-21 | External latch of the counters (light gun) | S | V2-02 |
| V2-22 | Savestate and reset | S | V2-03 |
| V2-23 | Test programs for layers, windows and colour calculation | L | V2-17 |

### SCSP: `top-scsp`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| SCSP-01 | Skeleton: registers, slot state | M | |
| SCSP-02 | Slot phase generator, PCM playback, loops | L | SCSP-01 |
| SCSP-03 | Envelope generator and key scaling | L | SCSP-02, R-08 |
| SCSP-04 | LFO, pitch and amplitude modulation | M | SCSP-02, R-08 |
| SCSP-05 | FM through the sound stack | L | SCSP-02, R-08 |
| SCSP-06 | Mixer, pan, direct and effect sends, master volume, DAC width | M | SCSP-02 |
| SCSP-07 | DSP: microprogram interpreter and delay memory | L | SCSP-06, R-08 |
| SCSP-08 | Timers and both interrupt systems | M | SCSP-01 |
| SCSP-09 | Sound RAM DMA and the slot monitor registers | M | SCSP-01 |
| SCSP-10 | 68EC000 wiring: address map, reset from the SMPC, interrupt levels | M | SCSP-08 |
| SCSP-11 | CD audio as external input | S | SCSP-06, CDB-06 |
| SCSP-12 | MIDI port stub | S | SCSP-01 |
| SCSP-13 | DSP and envelope test vectors written from the manual | M | SCSP-07 |
| SCSP-14 | Savestate and reset | S | SCSP-02 |

### CDB: `top-cdblock`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| CDB-01 | Skeleton: host registers, command table, state | M | |
| CDB-02 | Drive model: states, seek, double speed, pause, scan | L | K-08, R-10 |
| CDB-03 | Sector delivery and subcode | M | CDB-02 |
| CDB-04 | Status report and HIRQ rules | M | CDB-01, R-10 |
| CDB-05 | Drive commands: init, open, end transfer, play, seek, scan | L | CDB-02, CDB-04 |
| CDB-06 | CD audio output path | M | CDB-03 |
| CDB-07 | Selector: filters, connections, partitions, buffer pool | L | CDB-03 |
| CDB-08 | Buffer commands: sector length, get, delete, copy, move, put | L | CDB-07 |
| CDB-09 | Data transfer register and transfer states | M | CDB-08 |
| CDB-10 | File system layer: directory, file info, read file | L | CDB-07 |
| CDB-11 | Authentication and disc type result | M | CDB-05 |
| CDB-12 | Table of contents, session info, hardware info commands | M | CDB-05 |
| CDB-13 | Disc change, tray, reset from the SMPC | M | CDB-05 |
| CDB-14 | Savestate and reset | M | CDB-07 |
| CDB-15 | Command test programs | L | CDB-10 |

### CART and PAD

| Id | Ticket | Size | Dep |
|---|---|---|---|
| CART-01 | A-bus slot contract and identification byte | M | K-05, R-12 |
| CART-02 | Backup RAM cartridges and their save files | M | CART-01 |
| CART-03 | Extended RAM 1 MiB | S | CART-01 |
| CART-04 | Extended RAM 4 MiB | S | CART-01 |
| CART-05 | ROM cartridges | M | CART-01 |
| PAD-01 | Digital control pad | S | SMPC-07 |
| PAD-02 | 3D control pad, both modes | M | PAD-01 |
| PAD-03 | Shuttle mouse | S | PAD-01 |
| PAD-04 | Racing wheel | S | PAD-01 |
| PAD-05 | Mission stick, single and dual; twin stick | M | PAD-01 |
| PAD-06 | Multitap | M | PAD-01, K-06 |
| PAD-07 | Light gun | M | SMPC-08, V2-21 |
| PAD-08 | Mega Drive pads on the port | S | PAD-01 |

### BRD: `top-saturn` and MCH: `top-machine-saturn`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| BRD-01 | Skeleton: memory map, timing constants, console profiles | M | |
| BRD-02 | Clock generator and the two rates per standard | M | K-02 |
| BRD-03 | Memory decode: ROM, work RAM, backup RAM, MINIT / SINIT, unmapped rule | M | BRD-01 |
| BRD-04 | CPU bus arbitration: master, slave, SCU | L | K-03, SH-05 |
| BRD-05 | A-bus and B-bus routing and access costs | M | BRD-03, R-04 |
| BRD-06 | Interrupt wiring: SCU to master, blanking to slave, NMI | M | SCU-02 |
| BRD-07 | Internal backup RAM and its save file | S | BRD-03 |
| BRD-08 | Console profiles: models, regions, boot ROM selection | M | R-02 |
| MCH-01 | Skeleton: assembly, state layout | M | BRD-01 |
| MCH-02 | Exact run loop: two SH-2s, SCU, video timing | XL | BRD-04, SCU-04, V2-02 |
| MCH-03 | Audio domain: 68EC000 and SCSP, cross-domain sync | L | MCH-02, SCSP-10 |
| MCH-04 | CD domain and SMPC timing in the loop | L | MCH-02, CDB-05, SMPC-04 |
| MCH-05 | Boot ROM to the shell screen (first milestone) | L | MCH-04, BRD-08 |
| MCH-06 | First disc boot (second milestone) | L | MCH-05, CDB-11, V1-04, V2-05 |
| MCH-07 | Session: media, saves, reset, power, tray | M | MCH-05 |
| MCH-08 | Video output: resolutions, interlace, aspect | M | MCH-05 |
| MCH-09 | Savestate of the whole machine and its identity tests | L | MCH-06, K-09 |
| MCH-10 | Rewind and run-ahead costs (large state) | M | MCH-09 |

### DBG, DESK, TST, PERF

| Id | Ticket | Size | Dep |
|---|---|---|---|
| DBG-01 | Family debugger extension: processors and memory regions | M | MCH-05 |
| DBG-02 | SCU view: interrupts, DMA, DSP disassembly and step | M | DBG-01 |
| DBG-03 | VDP1 command list and frame buffer views | M | DBG-01 |
| DBG-04 | VDP2 layer, VRAM cycle and colour RAM views | L | DBG-01 |
| DBG-05 | SCSP slot view and 68000 debugging | M | DBG-01 |
| DBG-06 | CD block command log and buffer view | M | DBG-01 |
| DESK-01 | Sidebar entry, media recognition by system area, region choice | M | MCH-07 |
| DESK-02 | Boot ROM setup and missing-firmware screen | S | DESK-01 |
| DESK-03 | Controller choice per port, multitap, analogue mapping | M | PAD-06 |
| DESK-04 | Cartridge slot choice, automatic by title table | M | CART-04 |
| DESK-05 | Save management: internal and cartridge backup | M | CART-02 |
| DESK-06 | Locale strings (`locales/<lang>/saturn.ftl`) | S | DESK-01 |
| DESK-07 | Cheats and achievements wiring | M | MCH-09 |
| TST-01 | Harness for console test programs with result capture | M | MCH-05 |
| TST-02 | Run the licensed suites; record results per suite | M | TST-01, R-11 |
| TST-03 | Golden frames for VDP1 and VDP2 test programs | M | TST-01 |
| TST-04 | Two-processor timing programs written by us | L | TST-01 |
| TST-05 | Hardware lab queue entries for every open unknown | S | R-03 |
| PERF-01 | G6: block-timed SH-2 pair contract | L | MCH-06 |
| PERF-02 | Play run loop | XL | PERF-01, SH-02 |
| PERF-03 | Exact against Play comparison harness | L | PERF-02 |
| PERF-04 | SCU DSP bursts and idle skipping | M | PERF-02 |
| PERF-05 | Measure and tune: VDP2 line cost, SCSP, state size | L | PERF-02, V2-20, V1-15 |

### Later groups (not counted)

Video CD card (on `top-mpeg1`), low-level CD block (`top-sh7034`), modems,
keyboard, floppy drive, link cable, 31 kHz modes, GPU renderer that matches
the software one.

## Order

1. R-01, R-02, K-01 and the skeletons (SCU-01, SMPC-01, V1-01, V2-01,
   SCSP-01, CDB-01, BRD-01), which depend on nothing.
2. The kernel gaps K-02, K-03 and the `top-sh7604` group: nothing boots
   without the shared bus and the clock.
3. SCU, SMPC and VDP2 timing, then MCH-02 to MCH-05: the boot ROM reaches
   its shell without a disc. First milestone.
4. CD block command model, VDP1 sprites and VDP2 cell planes, then MCH-06:
   first disc boots. Second milestone.
5. The rest of VDP1, VDP2 and SCSP in parallel; cartridges and controllers.
6. Savestates, debugger, desktop.
7. Play.

## Milestones

Issues exist only for the open milestone. The others stay in the epic's
checklist until their milestone opens. Kernel gaps are filed by the
architecture side for all systems at once, so no ticket that waits for one is
in the first milestone's issue list.

| Milestone | Reached when | Tickets |
|---|---|---|
| 1. Shell | The boot ROM reaches its shell without a disc (MCH-05) | Now, no kernel gap: R-01..R-12; SCU-01..SCU-06, SCU-08..SCU-13; SMPC-01..SMPC-04, SMPC-07..SMPC-10; V1-01..V1-04, V1-11; V2-01..V2-08, V2-15, V2-16, V2-22; SCSP-01, SCSP-02, SCSP-08; CDB-01, CDB-04; PAD-01; BRD-01, BRD-03, BRD-05..BRD-08. After the gaps: K, SH, SCU-07, SMPC-05, SMPC-06, BRD-02, BRD-04, MCH-01..MCH-05 |
| 2. First disc | A disc boots (MCH-06) | CDB-02, CDB-03, CDB-05..CDB-15; the VDP1 and VDP2 tickets the first discs need; MCH-06, MCH-07 |
| 3. Complete hardware | Every chip ticket is closed | Rest of V1, V2, SCSP; CART; PAD; TST |
| 4. Product | Savestates, debugger, desktop | MCH-08..MCH-10, DBG, DESK |
| 5. Play | Full speed with results equal to Exact | PERF, V1-15, V2-20 |

## Debugger and desktop needs

Covered by the DBG and DESK groups. The points that are new for the product:
two main processors shown together with their shared-bus owner; a command
list debugger for VDP1; the VRAM cycle pattern view (the usual cause of a
missing plane in homebrew); twelve players; analogue controller mapping;
cartridge choice by title.

## Risks

1. **Timing between the two SH-2s, the SCU and the video chips.** The
   reputation of the machine. Most of the needed numbers are not in the
   manuals (U-4802, U-4803, U-4804, U-4812, U-4831). Mitigation: the Exact
   profile accounts every hand-over from the start; the numbers come from the
   reference (owner rule) and are parameters of the board, not constants in
   the chips.
2. **VDP1 and VDP2 exactness against speed.** The VDP2 colour calculation
   and rotation paths are large, and the VDP1 forward mapping must be
   reproduced pixel for pixel. Mitigation: specification-level test vectors
   before optimisation; worker threads only behind an identical-result
   contract (G4).
3. **Three kernel gaps on the critical path** (G1 shared bus, G2 rate
   change, G3 clock parameter in a crate under active speed work). Until they
   exist nothing boots. Mitigation: they are the first tickets and are owned
   by the architecture side.
4. The CD block command model follows a reference, not a specification: a
   streaming title can depend on timing we have not modelled. The low-level
   block stays possible behind the same registers.
5. Research was written from recalled documentation in this run: R-01 must
   finish before any chip ticket treats a number as settled.
6. Savestates are large (about 5 MiB of memories): rewind cost (MCH-10).
7. The [boot ROM census](README.md#boot-rom-manifest-r-02) covers eight images.
   The Samsung revision still needs an owner-supplied image. Reaching the
   shell with a real boot ROM is the separate MCH-05 milestone.
