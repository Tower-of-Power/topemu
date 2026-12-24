<!-- SPDX-License-Identifier: MPL-2.0 -->
# Commodore Amiga CD32: plan

- **Date:** 2026-12-23
- **Status:** in execution under [epic #2967](https://github.com/Tower-of-Power/topemu/issues/2967). The first milestone (chip cores and research) has one issue per ticket; later milestones stay in the epic's checklist until they open.
- **Based on:** [hardware research](README.md). Reference numbers `R1..R16` and unknown numbers `U-49xx` are the ones listed there.
- **Scope:** the CD32 console, PAL and NTSC. No Amiga computer model. The CDTV is left to the owner (D12).

## Decisions

| # | Decision | Rejected alternative, and why |
| --- | --- | --- |
| D1 | One machine, the CD32, with a PAL and an NTSC profile. | A generic "Amiga" machine with the CD32 as one configuration: the owner excluded the computers, and a generic machine would pull in floppy, hard disk and Zorro work that no console title needs. |
| D2 | A new chip crate `top-m68020` for the 68EC020. | Extending `top-m68000`: that crate is a generated micro-program for the 16-bit 68000 bus, pinned by behaviour digests and savestate identity that the Mega Drive family depends on. The 020 differs in the things the table encodes: a three-word pipeline, dynamic bus sizing on a 32-bit bus, an instruction cache, format-word stack frames, a second supervisor stack, new addressing modes whose extension words change the fetch sequence, and a timing model the manufacturer publishes as case tables rather than as micro-cycles (R3 §8). Sharing would put a second personality inside every hot path of the Mega Drive CPU and risk its digests for no shared behaviour. The two crates share conventions (bus traits, state layout style, test harness shape), not code. |
| D3 | Chip crates: `top-aga` (Alice and Lisa with the shared register map), `top-paula`, `top-cia8520`, `top-akiko`. | One crate per package (`top-alice`, `top-lisa`): the two chips are halves of one design that talk over the register address bus with fixed slot timing, a chip crate may not depend on another chip crate, and a third crate holding only the register map would be needed. Paula, the CIA and Akiko are self-contained and stay separate, so a later ECS machine could reuse them. |
| D4 | Time base: `DomainId::Cd32`, one grid of 401,310,000,000 ticks a second for both video standards ([ADR-0057](../../adr/0057-amiga-cd32-family.md) §2). A master crystal period is 14,143 ticks on PAL and 14,014 on NTSC; a super-high-resolution pixel is 1 crystal period, a CPU clock 2, a colour clock 8. | The crystal period as the tick, the first version of this decision: no CD audio sample or sector falls on a whole tick. A colour-clock tick: it cannot place a 35 ns pixel or the CPU clock edge inside a slot, and both are observable. |
| D5 | Two execution profiles. **Exact**: every colour clock is arbitrated (refresh, disk, audio, sprite, bit plane, Copper, Blitter, CPU), register writes take effect at their slot, Lisa draws from the slot stream. **Play**: the same register-write order and the same slot ownership rules, but Lisa and the Blitter are evaluated lazily in spans between events (a register write, a DMA pointer read, a line end), and the CPU runs instruction-granular between chip-bus accesses. Exact is written first and is the reference for Play. | A line-based "fast" renderer as the only engine: Amiga software changes registers mid-line through the Copper as a matter of course, and such an engine fails on ordinary titles. |
| D6 | CPU timing follows the manufacturer's tables plus bus-cycle stretching when the CPU loses a Chip RAM slot; where the manual is silent, the reference emulator's cycle-exact 020 mode is the contract (owner's baseline rule), recorded per case as an unknown. | Claiming 68000-style micro-cycle exactness: no public document describes the 020 at that level. |
| D7 | Original firmware is required: Kickstart 3.1 r40.60 and the extended ROM, identified by SHA-1. The AROS ROM becomes an optional firmware class only if research confirms it boots CD32 media (U-4950). | High-level emulation of `cd.device` or the boot: it would hide Akiko behind firmware-specific shortcuts. |
| D8 | Akiko's specification (R-2) is written before its CD registers. Any source may be read for it, the reference emulator included, and the reader may implement it; no code is copied ([knowledge policy](../../process/CLEAN-ROOM.md)). The crate marks every uncertain offset as an unknown. | Implementing from recollection: the register map has no manufacturer document and a silent guess here corrupts the CD path. |
| D9 | The CD drive is a timing model over `top-disc` (seek time, spin-up, 1× and 2× delivery, subcode with each frame). | Instant sector delivery: boot code and audio synchronisation depend on delivery rate. |
| D10 | The FMV module is a pluggable expansion part, built last, on `top-mpeg1`; MPEG-1 audio decoding is the library `top-mpeg1-audio`. The owner decides whether the module is built. | Building it into the base machine: only a handful of titles and Video CDs use it. |
| D11 | No floppy drive. Chipset test programs that ship as floppy images are run through a test-harness loader that places an executable in Chip RAM, or are rebuilt as project test discs. | A floppy drive model: it is computer hardware and out of scope. Paula's disk registers still answer as on a board with no drive. |
| D12 | The chipset model takes a revision parameter (`Aga` today) so that an ECS personality can be added later without a redesign. The CDTV itself is **not** planned here; it is about 30 to 40 further tickets (see the research note) and the owner decides. | Hard-wiring AGA everywhere: A500-era titles already force OCS-compatible behaviour, so the parameter costs little. |
| D13 | The picture is produced per line at the resolution the line used (low, high or super-high, possibly mixed), with both fields delivered for interlace. | Always rendering at 1280 pixels: four times the pixel work for the rare super-high-resolution line. |
| D14 | Controllers are pluggable parts: CD32 pad (default), two-button joystick, mouse; keyboard on the auxiliary port as an optional part. | Pad only: several titles need the mouse or keys. |
| D15 | Savestate family `cd32`, machine tag `CD32`, lock file `schemas/cd32.lock`; chunk tags and instance paths are in ADR-0057 §3. | — |

## Crate map

| Crate | Layer | Content | Depends on |
| --- | --- | --- | --- |
| `top-m68020` | chip | 68EC020: decode, effective addresses, semantics, exceptions, cache, bus cycles, timing | `top-bus`, `top-state`, `top-time` |
| `top-aga` | chip | Register map; Alice (beam, DMA slots, Copper, Blitter, pointers); Lisa (shifters, sprites, priority, palette, collision) | `top-state`, `top-time` |
| `top-paula` | chip | Audio channels, interrupt controller, UART, pots, disk register stub | `top-state` |
| `top-cia8520` | chip | Ports, timers, event counter, serial register, interrupt control | `top-state` |
| `top-akiko` | chip | Identification, chunky-to-planar, I²C lines, CD host interface | `top-state` |
| `top-cd32` | family | Board: memory map, overlay, ROM slots, controller ports and devices, EEPROM, drive model, expansion connector, FMV module, region profiles | the chip crates, `top-disc`, `top-mpeg1`, `top-cart` (if the firmware slots reuse its identity helpers) |
| `top-machine-cd32` | machine | Scheduler loop, state, media, input, video and audio output, session glue | `top-cd32`, the chip crates, `top-core`, `top-audio`, `top-bus`, `top-disc` |

Pattern: `top-a8` and `top-machine-a8` (ADR-0039), the kernel public API plan, and ADR-0041 for pluggable parts.

## Work breakdown

Sizes: S (under a day of agent work), M, L. Each group is in dependency order; groups start as soon as their "needs" are met. 136 tickets.

### R: research and specifications — 9

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| R-1 | Reference contract note: which emulator binds which component; how divergences are recorded | S | — |
| R-2 | Akiko register and buffer specification (U-4903, U-4910..U-4919) | L | R-1 |
| R-3 | CD drive command set, status flow and timing (U-4905, U-4912) | M | R-2 |
| R-4 | AGA bit-plane and sprite fetch slot patterns per `FMODE` (U-4901) | M | R-1 |
| R-5 | Lisa pipeline delays and AGA colour loading order (U-4902) | M | R-1 |
| R-6 | 68EC020 timing: case tables, pipeline refill, Chip RAM cycle stretching (U-4908) | L | R-1 |
| R-7 | Board wiring: CIA bits, pad lines, audio path, unmapped reads (U-4904, U-4906, U-4907, U-4930) | M | — |
| R-8 | FMV module: autoconfiguration, CL450 and L64111 host interfaces, keying (U-4940..U-4944) | L | — |
| R-9 | Firmware classes, boot trademark check and AROS status (U-4920, U-4921, U-4950); test-suite licences | M | — |

### C: `top-m68020` — 22

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| C-1 | Crate skeleton: register file, status register, control registers, state | S | — |
| C-2 | Opcode decode table for the 68EC020 instruction set (R4) | L | C-1 |
| C-3 | Effective addresses: 68000 modes and the brief extension word with scale | M | C-2 |
| C-4 | Full extension word: base and outer displacements, memory indirect pre- and post-indexed | M | C-3 |
| C-5 | Data movement: `MOVE`, `MOVEA`, `MOVEQ`, `MOVEM`, `MOVEP`, `LEA`, `PEA`, `EXG`, `SWAP`, `EXT`, `EXTB`, `CLR` | M | C-3 |
| C-6 | Integer arithmetic and compare families with their flags | M | C-3 |
| C-7 | Logic, shifts and rotates (register and memory) | M | C-3 |
| C-8 | 16-bit multiply and divide | S | C-6 |
| C-9 | 32-bit and 64-bit multiply and divide (`MULx.L`, `DIVx.L`, `DIVxL`) with overflow and undefined flags | M | C-8 |
| C-10 | Bit instructions and bit-field instructions | L | C-4 |
| C-11 | Decimal: `ABCD`, `SBCD`, `NBCD`, `PACK`, `UNPK` | S | C-3 |
| C-12 | Program control: branches with 32-bit displacement, `DBcc`, `Scc`, `JMP`, `JSR`, `RTS`, `RTR`, `RTD`, `LINK`, `LINK.L`, `UNLK` | M | C-3 |
| C-13 | `CAS`, `CAS2`, `TAS`, `CHK`, `CHK2`, `CMP2` | M | C-4 |
| C-14 | System control: `MOVEC`, `MOVES`, status register moves, `STOP`, `RESET`, `TRAP`, `TRAPcc`, `TRAPV`, `BKPT` | M | C-3 |
| C-15 | `CALLM`, `RTM` and the F-line path with no coprocessor | S | C-14 |
| C-16 | Exception processing: vectors through `VBR`, stack frame formats, `RTE` validation, master and interrupt stacks | L | C-14 |
| C-17 | Bus error and address error frames (formats `$A`, `$B`) and restart | L | C-16 |
| C-18 | Interrupt sampling, autovector acknowledge, trace `T0`/`T1` | M | C-16 |
| C-19 | Instruction cache: `CACR`, `CAAR`, fill, freeze, clear, visibility of self-modifying code | M | C-2 |
| C-20 | Bus cycles: dynamic bus sizing, misaligned transfers, read-modify-write | L | C-1 |
| C-21 | Timing: clock counts per instruction and addressing mode, pipeline refill (R-6) | L | C-20, R-6 |
| C-22 | Disassembler for the debugger | M | C-2 |

### A: `top-aga`, Alice half — 22

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| A-1 | Register map as types: address, name, owner chip, direction, revision (this run) | M | — |
| A-2 | Copper instruction model: `MOVE`, `WAIT`, `SKIP` encoding (this run) | S | A-1 |
| A-3 | Beam counters: PAL and NTSC, long and short fields, long and short NTSC lines, `VPOSR`/`VHPOSR` and their write forms | M | A-1 |
| A-4 | Programmable beam: `BEAMCON0`, totals, sync and blank positions | M | A-3 |
| A-5 | DMA slot allocator: fixed slots, `DMACON`, priorities, the owner of each colour clock | L | A-3 |
| A-6 | Copper engine: fetch slots, wake-up cost, `COPJMP`, restart at vertical blank, danger bit, blocked slots at line end | L | A-2, A-5 |
| A-7 | Bit-plane DMA in fetch mode 0: `DDFSTRT`/`DDFSTOP`, hardware limits, modulo add | L | A-5 |
| A-8 | Bit-plane DMA in fetch modes 1 to 3 (R-4) | L | A-7, R-4 |
| A-9 | Pointer and modulo write timing against a fetch in the same slot | M | A-7 |
| A-10 | Sprite DMA: control words, vertical start and stop state machine, pointer reload | M | A-5 |
| A-11 | Sprite DMA for 32 and 64-pixel sprites (R-4) | M | A-10, R-4 |
| A-12 | Blitter area mode: minterms, shifters, masks, ascending and descending | L | A-1 |
| A-13 | Blitter fill modes and carry | M | A-12 |
| A-14 | Blitter line mode, including the single-dot mode and texture register | M | A-12 |
| A-15 | Blitter cycle sequences per channel combination and slot sharing with the CPU (`BLTPRI`) | L | A-12, A-5 |
| A-16 | Blitter busy and zero flags, interrupt time, large-blit registers | M | A-15 |
| A-17 | Audio and disk DMA slots: pointer handling and the request lines from Paula | M | A-5 |
| A-18 | Refresh slots and strobe addresses | S | A-5 |
| A-19 | CPU access to Chip RAM and registers: slot grant, wait insertion, bus sharing rules | L | A-5 |
| A-20 | Interrupt sources of Alice: vertical blank, Copper, Blitter | S | A-6, A-16 |
| A-21 | Light pen latch and chip identification | S | A-3 |
| A-22 | Lazy evaluation layer for Play: span catch-up for the Blitter and DMA pointers | L | A-15 |

### L: `top-aga`, Lisa half — 16

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| L-1 | Bit-plane shifters and `BPLCON0` mode decode in three resolutions | L | A-7 |
| L-2 | Scroll: `BPLCON1` with the AGA extension bits | M | L-1 |
| L-3 | Colour table: 24-bit loading through banks and `LOCT`, read-back | M | A-1 |
| L-4 | Dual playfield and playfield priority (`BPLCON2`) | M | L-1 |
| L-5 | Extra-half-brite, HAM6 and HAM8 | M | L-3 |
| L-6 | `BPLCON4`: bit-plane XOR mask and sprite colour banks | S | L-3 |
| L-7 | Sprite shifters, attached pairs, horizontal position in 35 ns steps | M | A-10 |
| L-8 | Sprite resolution and width (`SPRES`, `FMODE`) | M | L-7, A-11 |
| L-9 | Sprite to playfield priority and sprites in the border | M | L-7, L-4 |
| L-10 | Collision detection: `CLXCON`, `CLXCON2`, `CLXDAT` | M | L-7 |
| L-11 | Display window: `DIWSTRT`, `DIWSTOP`, `DIWHIGH`, border blank and border transparency | M | L-1 |
| L-12 | Pipeline delays for colour, control and position writes (R-5) | L | L-1, R-5 |
| L-13 | OCS-compatible behaviour at reset and the documented compatibility quirks | M | L-1 |
| L-14 | Genlock and transparency outputs (needed by the FMV keying) | S | L-3 |
| L-15 | Picture output: per-line resolution, interlace fields, programmable line count (KERNEL-GAP 3) | L | L-1 |
| L-16 | Lazy span renderer for Play | L | L-12 |

### P: `top-paula` — 9

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| P-1 | Crate skeleton and register subset | S | — |
| P-2 | Interrupt controller: `INTENA`, `INTREQ`, level encode | S | P-1 |
| P-3 | Audio channel state machine (R1 fig. 5-x), period and volume | L | P-1 |
| P-4 | DMA handshake with Alice, pointer restart, interrupt time | M | P-3, A-17 |
| P-5 | Amplitude and period modulation (attach) | S | P-3 |
| P-6 | Output stage: stereo assignment, pulse-width volume, filter (R-7) | M | P-3 |
| P-7 | UART: `SERDAT`, `SERDATR`, `SERPER`, interrupts | M | P-2 |
| P-8 | Pot counters and `POTGO` output drive (the pad depends on it) | M | P-1 |
| P-9 | Disk registers with no drive attached | S | P-2 |

### I: `top-cia8520` — 6

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| I-1 | Crate skeleton: registers, ports and data direction | S | — |
| I-2 | Timers A and B: all control modes, one-shot and continuous, cascade | M | I-1 |
| I-3 | Event counter with alarm and latch behaviour | M | I-1 |
| I-4 | Serial register in both directions | S | I-2 |
| I-5 | Interrupt control register and its read-clear timing | S | I-2 |
| I-6 | `E`-clock synchronisation of CPU accesses | M | I-1 |

### K: `top-akiko` and the CD path — 12

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| K-1 | Crate skeleton, identification register | S | — |
| K-2 | Chunky-to-planar converter | S | K-1 |
| K-3 | I²C lines and a 24C08-class EEPROM model | M | K-1 |
| K-4 | CD interrupt request and enable registers, line to Paula (R-2) | S | R-2 |
| K-5 | Command and response channel with ring indices | M | K-4 |
| K-6 | Drive command set and status packets (R-3) | L | K-5, R-3 |
| K-7 | Sector delivery by DMA into the Chip RAM buffer slots | L | K-5 |
| K-8 | Subcode delivery (Q for position, R..W for CD+G) | M | K-7 |
| K-9 | Drive mechanics: spin-up, seek, single and double speed, lid | M | K-6 |
| K-10 | CD-DA playback path and mixing with Paula | M | K-9 |
| K-11 | NVRAM persistence through the session | S | K-3 |
| K-12 | Board glue Akiko owns on this console (R-7) | M | R-7 |

### B: `top-cd32` board — 9

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| B-1 | Crate skeleton, memory map decode, region profiles and timing constants | M | A-1 |
| B-2 | Reset, ROM overlay, firmware slots | S | B-1 |
| B-3 | Chip RAM, unmapped reads (R-7) | S | B-1 |
| B-4 | Controller ports: electrical model shared by all devices | M | P-8, I-1 |
| B-5 | CD32 pad | S | B-4 |
| B-6 | Joystick and mouse | S | B-4 |
| B-7 | Keyboard on the auxiliary port | M | I-4 |
| B-8 | Expansion connector model and autoconfiguration space | M | B-1 |
| B-9 | Audio board path: Paula plus CD-DA | S | P-6, K-10 |

### F: FMV module — 7

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| F-1 | Module as a pluggable expansion part, autoconfiguration identity, ROM slot | M | B-8, R-8 |
| F-2 | CL450 host interface over `top-mpeg1` | L | F-1 |
| F-3 | MPEG-1 audio layers I and II: use the library `top-mpeg1-audio`; only the feed from the system stream is left | L | — |
| F-4 | L64111 host interface | M | F-3, F-1 |
| F-5 | Video keying over the Lisa picture | M | F-2, L-14 |
| F-6 | Audio and video synchronisation and buffer timing | M | F-2, F-4 |
| F-7 | Video CD boot path check | S | F-6 |

### M: `top-machine-cd32` — 11

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| M-1 | Crate skeleton, machine state, power-on values | M | B-1, C-1 |
| M-2 | Exact run loop: colour-clock arbitration between Alice and the CPU | L | A-19, C-20 |
| M-3 | Time domain and region selection (KERNEL-GAP 1) | S | M-1 |
| M-4 | Firmware loading and classes (KERNEL-GAP 5) | M | B-2, R-9 |
| M-5 | Disc media: attach, swap, lid | M | K-9 |
| M-6 | Input mapping for pad, joystick, mouse, keyboard | M | B-5, B-6 |
| M-7 | Video output to the host picture contract | M | L-15 |
| M-8 | Audio output | S | B-9 |
| M-9 | Savestate identity, schema lock, standalone ids | M | M-1 |
| M-10 | Facade and session integration | M | M-2 |
| M-11 | Play profile run loop | L | A-22, L-16, M-2 |

### D: debugger and desktop — 8

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| D-1 | Family debugger extension: 68020 registers, disassembly, breakpoints | M | C-22, M-10 |
| D-2 | Copper list disassembler and beam-position breakpoints | M | A-6 |
| D-3 | DMA slot view: who owned each colour clock of a line | M | A-5 |
| D-4 | Custom register viewer with decoded bit fields; palette, sprite and bit-plane viewers | M | L-3 |
| D-5 | Blitter log and Akiko / CD command trace | M | A-15, K-6 |
| D-6 | Desktop: system entry, firmware prompts, controller profiles, region | M | M-10 |
| D-7 | Product strings in `locales/<lang>/cd32.ftl` | S | D-6 |
| D-8 | Compatibility list entry and cheats memory map | S | M-10 |

### T: tests — 5

| ID | Ticket | Size | Needs |
| --- | --- | --- | --- |
| T-1 | 68020 vector harness: format, generator licence check, run in CI-less focused tests | L | C-2, R-9 |
| T-2 | Test-program loader (D11) and project test-disc builder | M | M-2 |
| T-3 | Project tests for Copper, DMA slots and Blitter against documented cases; runner for the external OCS suites that licence allows | L | T-2 |
| T-4 | Project tests for Akiko (converter, EEPROM, CD interface) and the pad | M | T-2, K-7 |
| T-5 | Firmware boot milestones and a performance census row | M | M-10 |

## Foundations needed from the shared architecture

| # | KERNEL-GAP | Why |
| --- | --- | --- |
| 1 | Closed: `DomainId::Cd32 = 24` with one rate for both video standards | D4; ADR-0057 §2 |
| 2 | A CPU bus contract for a 32-bit data bus with dynamic bus sizing, and a way for a DMA arbiter to stretch a CPU bus cycle slot by slot | The 68000 contract is 16-bit; Alice grants or denies each colour clock to the CPU. To be confirmed against `top-bus` when C-20 and A-19 start |
| 3 | Picture contract: lines of different horizontal resolution in one frame (140, 70 and 35 ns pixels), interlace fields, a line count the guest can program | D13 |
| 4 | A generic expansion-slot part with autoconfiguration, outside the Mega Drive specific ADR-0041 wiring | FMV module (D10) |
| 5 | A firmware class with two required images and one optional image per part, and an optional free alternative class | D7 |
| 6 | Closed: MPEG-1 audio is the library crate `top-mpeg1-audio` (#3678) | F-3 |
| 7 | A family debugger extension slot for `cd32` | D-1..D-5 |

## Debugger and desktop needs

Developers on this machine think in Copper lists and DMA time. The debugger needs: 68020 disassembly with the cache and both supervisor stacks visible; a Copper list view that follows `COP1LC`/`COP2LC` and shows where on the screen each instruction runs; breakpoints on beam position and on a custom register write; the per-line slot ownership view; bit-plane, sprite and palette viewers that understand HAM and dual playfield; a Blitter log; an Akiko command trace. The desktop needs one sidebar entry, a firmware prompt for two images, the pad as the default controller with mouse and joystick as alternatives, a PAL / NTSC choice (PAL default), and NVRAM handled like other consoles' save memory.

## Risks

1. **AGA timing has no official cycle-level document.** The slot patterns of the fetch modes and Lisa's delays come from the reference emulator's behaviour. Mitigation: research tickets R-4 and R-5 first, an Exact engine that is slot-driven from the start, and project test programs that pin each documented case.
2. **The 68EC020 cannot be verified the way the 68000 was.** No public single-step vector set exists; the only generator is tied to an emulator. Mitigation: T-1 decides the licence question early; the manual's tables are the first oracle; firmware boot is the integration test.
3. **Akiko and the drive are known only through secondary sources.** A wrong buffer layout or command reply stops every disc at boot. Mitigation: D8 (specification first), the unknown files, and a command trace in the debugger from the first Akiko ticket.
4. **Performance.** Per-colour-clock arbitration at 3.5 MHz with up to 1280 pixels per line and a 14 MHz CPU is heavy. Mitigation: Play is designed with Exact (lazy spans), not bolted on.
5. **Scope creep toward the computers.** Much software assumes a keyboard, a floppy or a hard disk. The console scope holds: what a CD32 disc needs, nothing else.
6. **Test media.** The external chipset suites are floppy images for an A500 with Kickstart 1.3; using them needs the loader of D11 and a licence check.

## Order of work

R-1 and the skeleton tickets (C-1, A-1, A-2, P-1, I-1, K-1, B-1) first; then the CPU (C) and Alice (A) in parallel with Paula and the CIA; Lisa after the first bit-plane fetch; the machine loop when the CPU runs and Alice grants slots; firmware boot to the first Copper list; Akiko and the drive; the pad; desktop and debugger; Play; the FMV module last.
