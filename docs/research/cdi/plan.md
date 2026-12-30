<!-- SPDX-License-Identifier: MPL-2.0 -->
# Philips CD-i: plan

- **Date:** 2026-12-23
- **Slug:** `cdi`. Unknown range: U-4600..U-4699.
- **Research:** [README.md](README.md), [scc68070.md](scc68070.md).
- **Status:** in progress. Epic #2801; the first milestone's tickets are its
  sub-issues. The crates of the first milestone enter the workspace one by one.

**Goal.** A Mono-I player (CDI 210/00 and 220/20 class) that boots the owner's
system ROM, runs base-case discs with picture, ADPCM and CD-DA sound and a
pointing device, then the Digital Video Cartridge. Later boards follow as
separate cuts.

## Decisions

| # | Decision | Rejected alternative and why |
| --- | --- | --- |
| D1 | First board is Mono-I (MCD212, CDIC, SLAVE), 50 Hz and 60 Hz variants. | Mono-III/IV first: better CD chip documentation, but no hardware-checked reference notes and no dumped input firmware story as clear as Mono-I's. The two-chip SCC66470 boards: no register document. |
| D2 | The processor of the machine is `top-m68000`, owned by `top-cdi`. What the SCC68070 does differently (exception frames, clock counts, fault details) becomes a processor profile inside `top-m68000`, listed in the `top-scc68070` header as "needs the 68070 profile". Decided by the architecture review on 2026-12-24; it replaces the first form of D2 (an execution engine of its own in `top-scc68070`). | A second 68000-family engine: two places for every instruction and every flag bug. |
| D3 | `top-scc68070` holds only what the chip has around the processor, and has no dependency on `top-m68000`. | A chip-to-chip dependency, or a second copy of the arithmetic. |
| D4 | The on-chip peripherals (UART, I²C, timers, DMA, MMU, interrupt controller) live in `top-scc68070` as separate modules behind the processor's internal address decode (bit 31 set). | A `top-cdi` board module for them: they are part of the chip and return on any other SCC68070 machine. |
| D5 | The video chip is one chip crate, `top-mcd212`, that owns the display control program, both plane decoders, mixing, cursor, and the memory-control facts (DRAM slots, ROM overlay, acknowledge timing). The board crate owns the DRAM and ROM bytes. | Splitting display and system controller into two crates: one chip, one register file, shared timing. |
| D6 | Video is rendered line by line at the end of each line's control program, into the wide-timebase span model (ADR-0031), at 768 output pixels per line so that normal and double resolution planes mix without scaling decisions. | Per-pixel event rendering: nothing documented changes inside the active line except matte positions, which the line renderer handles as spans. |
| D7 | Exact profile timing for the processor is instruction-granular: the datasheet clock count per instruction, bus accesses issued in documented order at the start of the instruction's time, DRAM slot waits added per access from the MCD212 slot rule. This is recorded as a HACKS.md entry when implemented, because the true intra-instruction placement is unknown (U-4601). | Waiting for bus-cycle measurements: no hardware owner, and an unknown never blocks. |
| D8 | The CDIC is modelled from the published write-up plus reference behaviour, as a chip crate `top-cdic` whose header marks every register field with its evidence. The drive mechanism model is shared with the existing CD families through `top-disc`. | Skipping the CDIC by starting on a CIAP board: moves the same gap to the DVC and loses D1's advantages. |
| D9 | CD-ROM XA ADPCM decoding (levels A, B, C) is a small chip-layer crate `top-xa-adpcm`, pure and table-driven, because the later CIAP boards and other planned CD systems use the same coding. | Inside `top-cdic`: it would be copied for the CIAP. |
| D10 | Input starts with a high-level SLAVE (message protocol and pointing-device packets from the Philips note). Low-level 68HC05 emulation with the mask ROM is a later optional cut behind the same interface. | Low-level first: needs a new processor core and a firmware dump before the first picture, for no visible gain on base-case discs. |
| D11 | Pointing devices are pluggable parts on two ports (front and rear): relative mouse, maneuvering gamepad, absolute tablet, screen device (light gun), mapped to host mouse, pad and touch. | One fixed gamepad: CD-i titles assume a pointer; some require two devices. |
| D12 | NVRAM with clock is a chip crate `top-m48t08` (8 KB timekeeper), with the clock fed from emulated time seeded by a session value, never wall-clock time inside the core. | Host clock in the core: breaks determinism. |
| D13 | The Digital Video Cartridge is a pluggable expansion part (`top-cdi` module `dvc`), built on `top-mpeg1` for video and a new `top-mpeg1-audio` crate (layers I and II). Its register model follows the reference emulator where documentation stops (U-4680..U-4684). | Building it into the machine: base-case players exist without it and at least one title behaves differently with it. |
| D14 | Disc support: `top-disc` gains Mode 2 sector kinds (Form 1, Form 2, formless) and subheader access; the CD-i label and file-system reader goes to `top-content` for identification only. CD-i Ready and bridge discs are identified by the importer and need no core change beyond pregap reads. | A CD-i-only disc reader in the family crate: the Mode 2 gap is shared with every later CD system. |
| D15 | Firmware is required and identified by SHA-1 per player model: system ROM, cartridge ROM, optional SLAVE ROM. No free replacement is planned. | A replacement CD-RTOS: an operating system project of its own. |
| D16 | Region is a machine option (50 Hz or 60 Hz crystal and field timing), chosen from the system ROM identity, overridable. | Deriving it from the disc: discs carry no region. |
| D17 | Save-state identity: one chunk per chip crate, family lock file `schemas/cdi.lock`, shared chips (`top-mpeg1`, the 68000 arithmetic) in `schemas/shared.lock`. Numbers are assigned at integration. | Reusing another family's lock file. |
| D18 | No Play profile in the first plan. The whole machine is light (one 15 MHz processor, a line renderer). A Play profile is considered only for the cartridge decoder if measurements ask for it. | Designing a fast engine before the exact one exists. |

## Crate map

| Crate | Layer | Content | Depends on |
| --- | --- | --- | --- |
| `top-scc68070` | chip | UART, I²C, timers, DMA, MMU, interrupt controller, on-chip address decode; the specification of the processor differences | `top-state` |
| `top-mcd212` | chip | registers, display control program, plane decoders, mixer, cursor, memory-control timing | `top-state`, `top-time` |
| `top-cdic` | chip | sector buffers, selection, register file, interrupt and DMA start, ADPCM playback. Works on bytes: the family reads the disc | `top-state`; `top-xa-adpcm` once it is a library crate |
| `top-xa-adpcm` | library | sound-group parser, level A/B/C decoder, exact-ratio resampler taps | `top-state` |
| `top-m48t08` | chip | 8 KB RAM and timekeeper registers | `top-state` |
| `top-mpeg1-audio` | chip | MPEG-1 audio layers I and II | `top-state` |
| `top-cdi` | family | board decode, DRAM and ROM, SLAVE (high-level), pointing devices, attenuator and mixer, cartridge part, profiles, timing constants | the chip crates above, `top-m68000`, `top-disc`, `top-mpeg1`, `top-audio` |
| `top-machine-cdi` | machine | assembly, run loop, session, state, input and video adapters, as `top-machine-a8` does | `top-cdi`, chip crates, `top-core`, `top-bus`, `top-time`, `top-state` |
| later: `top-mcd221`, `top-mc68hc05` | chip | CIAP for Mono-III/IV; low-level SLAVE and IKAT | — |

Each module header holds the hardware specification (overview, register map,
numbered quirks, unknowns, references), as the project rule says.

## Foundations needed from the shared architecture

| Tag | Need | Why |
| --- | --- | --- |
| KERNEL-GAP 1 | `top-disc`: Mode 2 sector kinds (`Mode2Form1`, `Mode2Form2`, formless) on `SectorKind`, with subheader accessors and Form 1 correction entry points. | Every CD-i sector is Mode 2. Today the normalized frame knows Mode 1 and Audio. Shared with the later CD systems. |
| KERNEL-GAP 2 | `top-m68000`: a processor profile for the SCC68070 (frames with a format word, clock table, restartable faults). | D2. Replaces the arithmetic export asked for first. |
| KERNEL-GAP 3 | A processor-owned internal bus region: accesses the processor answers itself (address bit 31 set) without a bus transaction, still visible to the debugger and watchpoints. | The SCC68070 peripherals. Other planned chips with on-chip peripherals need the same. |
| KERNEL-GAP 4 | Restartable bus error in the bus protocol: a slave can refuse an access so that the master re-runs the instruction after the handler returns. | The SCC68070 MMU and the MCD212 bus-error timer. |
| KERNEL-GAP 5 | Expansion parts that add memory and a second video source mixed by the main video chip (the cartridge picture is keyed behind the planes). | The Digital Video Cartridge. Related to ADR-0041 pluggable connections. |
| KERNEL-GAP 6 | A session-seeded real-time clock service for timekeeper chips, deterministic and saved. | D12. Other families already have clocks; a shared rule avoids a per-family answer. |
| KERNEL-GAP 7 | Pointer-class input in the host API: relative motion, absolute position and screen-device coordinates, per port, with host mouse capture. | D11. Light-gun families share it. |
| KERNEL-GAP 8 | A domain id for the family clock and the content-layer identification of CD-i discs (label probe, Ready and bridge detection). | Integration numbers are the guardian's to assign. |

## Execution profiles

- **Exact (the only profile at first).** Processor per D7. MCD212 per line with
  the documented DRAM slot rule. CDIC at sector granularity (75 Hz) with
  sub-sector audio buffer timing. Audio produced at 44 100 Hz from exact
  ratios.
- **Play.** Not planned (D18). If the cartridge decoder needs it, the candidate
  is decoding MPEG pictures on a worker with deterministic presentation times,
  beside the exact decoder, never instead of it.

## Work breakdown

Sizes: S up to a day of agent work, M two or three, L a week. Order is
dependency order; tickets in one group can run in parallel unless a dependency
says otherwise. 96 tickets.

### A. Specifications and scaffolding (9)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| A1 | SCC68070 processor differences header (frames, timing rule, missing and added features) | M | — |
| A2 | SCC68070 on-chip peripheral headers (UART, I²C, timers, DMA, MMU, interrupts) | M | — |
| A3 | MCD212 header: registers, control program, coding, mixing, memory control | M | — |
| A4 | CDIC header with evidence marks per field | M | — |
| A5 | Board header: memory map, interrupts, clocks, reset sequence | S | A1–A4 |
| A6 | SLAVE protocol and pointing-device header | S | — |
| A7 | Cartridge header (versions, RAM, decoder model, unknowns) | M | — |
| A8 | Disc format note: Mode 2 forms, label, real-time records and Ready (written, `top-cdi`). Other bridge layouts remain open under U-4695 | M | — |
| A9 | ADR for the CD-i family (domain, crates, profiles, firmware policy) | S | A1–A8 |

### B. Shared foundations (8)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| B1 | KERNEL-GAP 1: Mode 2 kinds and subheader access in `top-disc` | M | A8 |
| B2 | Form 1 error correction entry and Form 2 detection tests | S | B1 |
| B3 | KERNEL-GAP 2: public arithmetic and decode module in `top-m68000` | M | — |
| B4 | KERNEL-GAP 3: processor-internal region in the bus and debugger model | M | — |
| B5 | KERNEL-GAP 4: restartable bus error in `top-bus` | M | — |
| B6 | KERNEL-GAP 6: deterministic clock service for timekeeper chips | S | — |
| B7 | KERNEL-GAP 7: pointer-class input in the host API (written, ADR-0065; the devices are in `top-session`, `cdi/input.rs`) | M | — |
| B8 | Importer: plain, Ready and explicitly labelled bridge discs, with lead-in type for the drive (written, `top-content`, `ResidentDisc::cdi_media`) | M | B1, A8 |

### C. Processor (17)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| C1 | Crate skeleton: registers, status register, state structures | S | A1 |
| C2 | Opcode decode table from the Philips manual | M | C1 |
| C3 | Addressing modes and operand access order (no work: the addressing modes of `top-m68000` serve, D2) | M | C2 |
| C4 | Data movement and logic instructions (no work: `top-m68000` executes them, D2) | M | C3 |
| C5 | List of the processor differences for the profile, with sources | S | A1 |
| C6 | Shifts, bit operations, `TAS` (no work: `top-m68000` executes them, D2) | S | C3 |
| C7 | Program control, `MOVEM`, `LINK`, `STOP`, `RESET` (no work: `top-m68000` executes them, D2) | M | C3 |
| C8 | Exception processing with format-word frames; `RTE` format check (part of the `top-m68000` profile, D2) | M | C4 |
| C9 | Bus error and address error long frame; instruction restart (part of the `top-m68000` profile, D2) | L | C8, B5 |
| C10 | Timing table per instruction and addressing mode (part of the `top-m68000` profile, D2) | M | C4–C7 |
| C11 | Interrupt controller: latched inputs, priority registers, autovectors (written; `top-scc68070`) | M | C8 |
| C12 | Timer module (written; `top-scc68070`) | M | C11 |
| C13 | UART (written; `top-scc68070`) | M | C11 |
| C14 | I²C interface (written; master side; `top-scc68070`) | S | C11 |
| C15 | DMA channels (written; the bus owner performs the cycles; `top-scc68070`) | M | C11 |
| C16 | MMU (segment descriptors; off after reset; written, `top-scc68070`) | M | C9 |
| C17 | Own test programs: instruction results against 68000 vectors, frames and timing against the datasheet | M | C10 |

### D. Video (18)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| D1 | Crate skeleton: register file, control-program instruction decode, state | S | A3 |
| D2 | Raster timing: line and field counters for 50 Hz, 60 Hz, 28 MHz, interlace (written, `top-mcd212`) | M | D1 |
| D3 | ICA execution per field (written, `top-mcd212`) | M | D2 |
| D4 | DCA execution per line, pointer stepping, automatic stop (written, `top-mcd212`) | M | D3 |
| D5 | Status bits, interrupt sources and acknowledge (written, `top-mcd212`) | S | D3 |
| D6 | CLUT banks and CLUT8, CLUT7, CLUT7+7, CLUT4 decoding (written, `top-mcd212`) | M | D4 |
| D7 | RL7 and RL3 decoding (written, `top-mcd212`) | S | D6 |
| D8 | DYUV decoding with interpolation and conversion (written, `top-mcd212`) | M | D4 |
| D9 | RGB555 decoding (written, `top-mcd212`) | S | D4 |
| D10 | Pixel repeat (mosaic file type) and pixel hold (written, `top-mcd212`) | S | D6 |
| D11 | Transparency conditions and colour key with mask (written, `top-mcd212`) | M | D6 |
| D12 | Matte registers and flags (written, `top-mcd212`) | M | D11 |
| D13 | Plane weights and mixing, plane order, backdrop (written, `top-mcd212`) | M | D11 |
| D14 | Cursor (written, `top-mcd212`) | S | D13 |
| D15 | Memory control: ROM overlay after reset, DRAM slots, acknowledge delays, bus-error timer (written, `top-mcd212`) | M | D2 |
| D16 | Standard-window (`ST`) cropping and overscan presentation (written, `top-mcd212`) | S | D13 |
| D17 | Interlaced output and field parity to the presentation layer | M | D13 |
| D18 | Own test programs for every coding and for the control program | M | D14 |

### E. CD interface and audio (14)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| E1 | `top-xa-adpcm`: sound-group parser and level A/B/C decoder | M | — |
| E2 | Exact-ratio resampling to 44 100 Hz | S | E1 |
| E3 | ADPCM vectors computed from the Green Book equations (written, `top-xa-adpcm`) | S | E1 |
| E4 | `top-cdic` skeleton: buffers, register file, state | S | A4 |
| E5 | Drive model: seek, spin, read at 75 Hz through `top-disc` | M | B1, E4 |
| E6 | Sector filter on file and channel masks; buffer selection (written, `top-cdic`, including the live command during playback) | M | E5 |
| E7 | Commands: read, seek, stop, table of contents, CD-DA play (written, `top-cdic` and `top-machine-cdi`, including reset and update during a read) | L | E6 |
| E8 | Interrupts and the DMA request to the processor (written, `top-cdic` and `top-machine-cdi`, U-4641 and U-4642) | M | E7, C15 |
| E9 | Audio sector routing to the ADPCM decoder; sound maps from memory | M | E7, E1 |
| E10 | CD-DA playback and subchannel Q delivery | M | E7 |
| E11 | Attenuator and mixer | S | E9 |
| E12 | Audio output through `top-audio` | S | E11 |
| E13 | Error paths: unreadable sectors, mode mismatch, lid open (written, `top-cdic` and `top-machine-cdi`, U-4649) | M | E7 |
| E14 | CDIC timing calibration against the reference contract (written, `top-cdic` and `top-machine-cdi`, U-4643) | M | E8 |

### F. Board and machine (13)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| F1 | `top-cdi` skeleton: memory map, DRAM, ROM, timing constants, profiles | S | A5 |
| F2 | Bus decode and interrupt wiring, including shared CDIC and cartridge `IN4` (written, `top-cdi`, `top-machine-cdi`) | M | F1, C11, D5 |
| F3 | `top-m48t08` and NVRAM persistence | M | B6 |
| F4 | High-level SLAVE: channels, messages, interrupt | M | A6 |
| F5 | Pointing devices: relative, maneuvering, absolute, screen (written, `top-cdi`, `top-machine-cdi`, U-4661) | M | F4, B7 |
| F6 | Firmware identification by SHA-1 and model table (written, `top-cdi`) | S | — |
| F7 | `top-machine-cdi` skeleton modelled on `top-machine-a8` | M | F1 |
| F8 | Run loop and scheduling of processor, video, CD | M | F7, C10, D4, E5 |
| F9 | Save-state chunks and lock rows | M | F8 |
| F10 | Workspace integration: members, domain id, lints, facade | S | F9, guardian numbers |
| F11 | First boot milestone: system ROM reaches the player shell | L | F8 |
| F12 | First disc milestone: a base-case disc shows picture and sound | L | F11, E9 |
| F13 | 50 Hz and 60 Hz variants and model options | S | F11 |

### G. Digital Video Cartridge (10)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| G1 | `top-mpeg1-audio`: layer I and II decoder | L | — |
| G2 | Cartridge part: RAM extension and ROM mapping (written, `top-cdi::dvc`, `top-machine-cdi`) | M | F2, A7 |
| G3 | Video decoder register model on `top-mpeg1` (F2 implements `VIER`, `VISR`, `ICR` and the vertical blank input. G4 adds `VTIM`, `TRLD` and the timer interrupt) | L | G2 |
| G4 | Audio decoder register model (written, `top-cdi::dvc` and `top-machine-cdi`, including DSP attenuation writes and the timer poll) | M | G1, G2 |
| G5 | Stream delivery from the CD interface to the cartridge | M | G3, E8 |
| G6 | Picture output keyed behind the MCD212 planes | M | G3, D13 |
| G7 | Decoder timing and buffer levels | M | G5 |
| G8 | Still pictures, slow motion, window and scaling features | M | G3 |
| G9 | Video CD and bridge disc play through the cartridge ROM | M | G5, B8 |
| G10 | Cartridge version options | S | G3 |

### H. Desktop, debugger and release (7)

| ID | Ticket | Size | Depends on |
| --- | --- | --- | --- |
| H1 | Session and library integration, sidebar entry, firmware prompts | M | F10 |
| H2 | Input mapping: mouse capture, pad as maneuvering device, second port | M | F5, H1 |
| H3 | Debugger: processor, on-chip peripherals, disassembly | M | F10 |
| H4 | Debugger: video viewer (planes, control program per line, colour tables, mattes) | M | H3 |
| H5 | Debugger: CD interface and sector log, audio channel view | M | H3 |
| H6 | Strings in `locales/<lang>/cdi.ftl` | S | H1 |
| H7 | Performance census entry and compatibility notes | S | F12 |

Later cuts, not counted: Mono-III/IV with `top-mcd221`, low-level SLAVE and
IKAT with `top-mc68hc05`, the SCC66470 boards, the keyboard, the modem and
network titles.

## Debugger and desktop

- Processor view with the on-chip peripheral registers decoded, including the
  interrupt priority registers and the pending latches.
- Video view: both planes before mixing, the decoded control program for a
  chosen line (the equivalent of a register log, since most registers are
  written by that program), colour tables per bank, matte flags per line.
- CD view: current position, filter masks, buffer contents, a sector log with
  subheader fields, the ADPCM level and channel.
- Desktop: firmware by SHA-1 with a clear message naming the model, a pointer
  that captures the host mouse, two ports, a region option, a cartridge option.

## Risks

1. **The CDIC has no datasheet.** Its bits, commands and timing come from one
   write-up and from reference behaviour. A wrong model shows up as discs that
   do not load or audio that drifts. Mitigation: evidence marks per field,
   unknown files, the reference contract, a later CIAP board as cross-check.
2. **The cartridge decoder registers are undocumented and the references share
   one lineage.** Mitigation: a pluggable part, D13, and the MPEG decoding
   itself on the standard, which is public.
3. **Processor timing is known per instruction only.** Titles that race the
   video beam or the CD may depend on finer timing. Mitigation: D7 as a
   registered hack, own timing tests, hardware measurements requested.
4. No hardware and no firmware in the project's pool yet: the first boot
   milestone waits for the owner's dumps.
5. No redistributable test suite: the project writes its own.
