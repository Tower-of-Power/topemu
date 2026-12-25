<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo 64 and 64DD: family plan (slug `n64`)

- **Date:** 2026-12-23
- **Status:** plan for a new family, written after [hardware.md](hardware.md). Epic: [#2822](https://github.com/Tower-of-Power/topemu/issues/2822). Its sub-issues cover the first milestone only, the chips that stand alone; later milestones stay a checklist in the epic.
- **Unknown range:** U-5100..U-5199 (sub-ranges in hardware.md, section 8).
- **Policy:** [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Written from documentation only.

## 1. Scope

In: the Nintendo 64 console (NTSC, PAL, MPAL as a variant), cartridges with
every save type, the Expansion Pak, the standard controller, Controller Pak,
Rumble Pak, Transfer Pak (with a real Game Boy cartridge from `top-gb`), the
mouse, the cartridge clock, and the 64DD as a pluggable part in the last
phase.

Out: the iQue Player, the Aleck64 arcade board, the voice unit until its
commands are documented, the network keyboard and modem, development
hardware.

## 2. Decisions

| # | Decision | Alternative rejected, and why |
|---|---|---|
| D1 | **Reference:** ares for the whole system; Angrylion RDP Plus for RDP pixels and VI filters; hardware-verified test ROMs (n64-systemtest and its successor) outrank both where they disagree. | CEN64 as the primary: development stopped and it is incomplete. An HLE-first emulator: its behaviour is not the hardware's. |
| D2 | **The exact VR4300 interpreter is instruction-stepped with exact cycle counts.** Visible pipeline effects are rules on top of it: delay slot, annulled likely branches, load interlock, multi-cycle multiply, divide and FPU operations, CP0 write latency. | A stage-by-stage pipeline simulation: several times slower, and every effect software can see is expressible as a rule. If a test ROM shows an effect the rules cannot express, it becomes an unknown and the rule set grows. |
| D3 | **Caches are modelled in Exact** (tags and data, the `CACHE` instruction), and absent in Play. | No cache model: test ROMs and self-modifying code that forgets a flush would differ from hardware. Caches in Play: cost without a known title that needs it. |
| D4 | **Floating point is integer-only software arithmetic**, shared with the V810 work in a common crate, bit-identical on every host, including the unimplemented-operation cases. | The host FPU: NaN payloads, denormal handling and rounding of conversions differ between x86-64 and ARM64, which breaks movies and netplay; the workspace also forbids float arithmetic in chip crates. |
| D5 | **The RSP is emulated at low level.** The exact interpreter runs the game's own microcode. High-level emulation of the common graphics and audio microcodes is a later, optional Play engine, per microcode, admitted only when its output equals LLE on a conformance set. | HLE first: fast to show pictures, but it is a different machine per microcode family, cannot be exact, and the owner chose exactness first. |
| D6 | **The RDP reference is an exact software rasteriser.** It consumes the command list, may run on worker threads, and its result never depends on thread timing. A GPU renderer is added later and must equal it pixel for pixel (Metal first). | A GPU-first approximate renderer: it cannot reproduce coverage, the blender or the VI filters, and it would become the de facto behaviour. |
| D7 | **RDRAM keeps its hidden bits** in a separate plane (two bits per 16-bit word), written by the RDP and read by the RDP and VI. | Nine-bit bytes in a 16-bit array: doubles the memory touched by every processor access for bits the processor cannot see. |
| D8 | **The VI produces the final picture**, filters included (anti-alias, divot, de-dither, gamma, resampling), in the core. Presentation receives finished RGB fields. | Filters as a presentation shader: they depend on coverage in the hidden bits and are part of what the console outputs. Enhancement (higher internal resolution) is a later draw-list feature under ADR-0044. |
| D9 | **The boot ROM held in the PIF is real firmware**, required by SHA-1 per region in Exact, executed by our VR4300. The PIF microcontroller itself is a behavioural model (command byte, joybus frames, checksum compare, reset timing). A **direct boot** from the documented post-boot state is offered when the file is absent (owner question 1). | Emulating the PIF microcontroller from its internal program: not needed for any observable behaviour that is documented. Direct boot as the only path: skips real firmware that takes measurable time and sets state. |
| D10 | **CIC chips are behavioural models**, selected by the checksum of the cartridge boot code; the 6105 challenge is implemented from documentation. | Asking the user for the CIC type. |
| D11 | **Controllers, paks and the Game Boy cartridge are nested pluggable parts:** port → device → pak → cartridge. The Transfer Pak holds a cartridge object from `top-gb`. | A fixed "controller with pak enum" in the machine: blocks the composition the owner asked for. |
| D12 | **Save type, clock and pak facts come from a database by content hash**, with the homebrew header honoured and a user override. | Probing heuristics (watch which hardware the game touches): wrong for games that probe several types. |
| D13 | **Scheduling is block-timed.** One domain whose rate depends on the video standard holds the processor, the RCP and the video clock as whole ticks ([ADR-0059](../../adr/0059-nintendo-64-family.md) §2). Exact orders the accesses of processor, RSP and RDP by tick (§4); Play runs the same models in bigger pieces. | A second domain for the video clock, which this plan proposed first: every video and audio event would convert between domains. Per-cycle interleaving in Play: the cost of the recompiler would be wasted on synchronisation. |
| D14 | **The 64DD is a part on the cartridge-bus expansion connector**, last phase, with its ROM by SHA-1. | Folding it into the console: the console exists without it for every cartridge title. |
| D15 | **Crate split by silicon:** `top-vr4300`, `top-rsp`, `top-rdp` and `top-joybus` are chip crates; the interfaces of the RCP that are small (MI, VI, AI, PI, SI, RI) and the board live in the family crate `top-n64`. | One RCP crate: the RSP and RDP are each larger than most existing chips, and the RDP needs its own test harness. |
| D16 | **Cartridge images are normalised to big-endian at load** (three dump layouts exist), and identity is the hash of the normalised image. | Keeping the file's byte order in memory. |
| D17 | **Recompilers come from the shared foundation**, never a family-private code generator. This family supplies two front ends (VR4300, RSP) and the equivalence tests against its exact interpreters. | A private recompiler: the Dreamcast and Saturn need the same back ends. |

## 3. Crate map

| Crate | Layer | Contents | Depends on |
|---|---|---|---|
| `top-vr4300` | chip | register model, CP0, TLB, caches, exception model, decode table, exact interpreter, disassembler | `top-state`, `top-softfloat` |
| `top-softfloat` | chip (shared) | IEEE 754 single and double in integer arithmetic, rounding modes, exception flags | `top-state` |
| `top-rsp` | chip | scalar core, vector unit, SP interface registers, DMA requests | `top-state` |
| `top-rdp` | chip | command decoder, state, texture memory, exact software rasteriser | `top-state` |
| `top-joybus` | chip | joybus frame codec, controller, mouse, paks, EEPROM, cartridge clock | `top-state` |
| `top-n64` | family | MI, VI (timing and filters), AI, PI, SI, RI, RDRAM with hidden bits, PIF and CIC models, cartridge (ROM, SRAM, FlashRAM), memory map, clock constants | the chip crates, `top-cart` |
| `top-n64dd` | family | 64DD drive, disk format, clock | `top-n64`, `top-state` |
| `top-machine-n64` | machine | assembly, scheduler glue, session, state, video and audio output, controller routing | all of the above, `top-core`, `top-audio`, `top-bus`, `top-time`, `top-gb` |

Pattern: `top-a8` and `top-machine-a8` (family and machine layers, `[package.metadata.top-arch]`), and the V810 crate for a processor with an on-chip FPU.

## 4. Foundations needed from the shared architecture

Each is a **KERNEL-GAP**: this family cannot supply it alone.

| # | Foundation | What this family needs from it |
|---|---|---|
| KERNEL-GAP G1 | Block-timed execution | an event scheduler where a processor runs to the next event; two unrelated clock domains; rates above 100 MHz |
| KERNEL-GAP G2 | Cached interpreter and recompiler (foundation B) | a shared intermediate form, x86-64 and ARM64 back ends, code-cache invalidation on memory writes, exact exceptions inside a block, and a harness that proves a front end equal to the exact interpreter |
| KERNEL-GAP G3 | Shared deterministic floating point | lift the V810 integer arithmetic into `top-softfloat`; add double precision, all rounding modes and flags |
| KERNEL-GAP G4 | Exact software rasteriser on worker threads | a sanctioned way to use host threads from the core without breaking determinism (results independent of scheduling), with synchronisation points when the guest reads the frame buffer |
| KERNEL-GAP G5 | GPU renderer equal to the software one (foundation D, Metal first) | integer-exact compute or fragment pipelines, read-back, and an equality harness against G4 |
| KERNEL-GAP G6 | Nested pluggable parts | port → controller → pak → Game Boy cartridge, as an extension of the ADR-0041 connection model, with per-part saves |
| KERNEL-GAP G7 | Content facts by hash | save type, CIC, clock, Expansion Pak and pak support per image |
| KERNEL-GAP G8 | Interlaced and progressive field output | 240p, 480i and the mixed modes games switch between |
| KERNEL-GAP G9 | Large state | 8 MiB of RDRAM plus hidden bits with dirty-page snapshots; rewind cost |
| KERNEL-GAP G10 | Firmware by SHA-1 per region | PIF images and the 64DD ROM in the firmware pool and the desktop's firmware screen |

## 5. Execution profiles

| Profile | Processor | RSP | RDP | Expected speed |
|---|---|---|---|---|
| **Exact** | interpreter, cycle counts, caches, TLB | interpreter, one-instruction quantum | software, in command order | below real time on most hosts today; it is the reference |
| **Play** | recompiler, block-timed, no cache model | recompiler, task-slice quantum | software on worker threads, later GPU | real time |
| **Play, HLE (later, optional)** | as Play | high-level microcode handlers where proven equal | as Play | faster on weak hosts |

Play must equal Exact in picture and sound on the conformance set. Where it
knowingly differs (cycle timing visible to test ROMs, cache effects), the
difference is listed per title in the compatibility notes.

## 6. Debugger and desktop

Debugger (family module `debug/family/n64.rs`): 64-bit register view with the
32-bit sign-extension check, CP0 and TLB viewer, FPU registers as raw bits and
value, MIPS disassembly for both processors, RSP vector registers and
accumulator, microcode identification by hash, RDP command-list viewer with
per-command frame-buffer preview, texture memory and tile viewer, VI register
and filter toggles (debug only), PI/SI DMA log, joybus frame log, memory
viewer with virtual and physical addressing.

Desktop: firmware screen entries (PIF by region, 64DD ROM), controller
mapping with analog stick range and dead zone, pak selection per port with
Controller Pak files and a Transfer Pak cartridge chooser, Expansion Pak
switch, region selection, the save-type override, 64DD disk slot.

## 7. Work breakdown

Sizes: S up to one day, M two to three days, L about a week, XL more than a
week. "Needs" lists tickets or foundations that must be done first. Tickets
of one group with no "Needs" between them can run in parallel.

### 7.1 Research and specs (R, 14 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| R-REF | Pin reference revisions and settings; CLEAN-ROOM table row | S | — |
| R-VEC | Search for processor test vectors; decide how to generate our own from the reference | M | R-REF |
| R-LIB | Library facts: title count, save types, CIC, pak use, by image hash | M | — |
| R-SPEC-CPU | Re-read the NEC manual: instruction set, timing table, exceptions, CP0 | L | — |
| R-SPEC-FPU | FPU rounding, flags and unimplemented-operation cases | M | — |
| R-SPEC-TLB | TLB, address spaces in 32- and 64-bit modes | M | — |
| R-SPEC-RSP | RSP scalar core, vector unit, per-instruction clamp and flag rules, tables | L | — |
| R-SPEC-RDP-CMD | RDP command formats | M | — |
| R-SPEC-RDP-PIPE | RDP pipeline: edges, coverage, texture, combiner, blender, depth | XL | — |
| R-SPEC-VI | VI timing and filters | M | — |
| R-SPEC-IO | AI, PI, SI, MI, RI, RDRAM registers | M | — |
| R-SPEC-PIF | PIF behaviour, CIC variants, boot state | M | — |
| R-SPEC-JOY | Joybus, paks, EEPROM, clock, FlashRAM | M | — |
| R-SPEC-DD | 64DD drive, disk format, registers | L | — |

### 7.2 Skeletons (S0, 8 tickets; started in this run)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| S0-CPU | `top-vr4300`: registers, CP0, exception model, decode table | M | — |
| S0-RSP | `top-rsp`: registers, vector unit structures, decode table | M | — |
| S0-RDP | `top-rdp`: command decoder and state structures | M | — |
| S0-JOY | `top-joybus`: frame and device structures | S | — |
| S0-FAM | `top-n64`: memory map, register blocks, clock constants | M | — |
| S0-MACH | `top-machine-n64`: assembly skeleton | M | S0-FAM |
| S0-INT | Integration: workspace members, domain id, schema lock, facade | M | all S0, guardian's numbers |
| S0-FW | Firmware pool entries by SHA-1 | S | KERNEL-GAP G10 |

### 7.3 VR4300 (CPU, 26 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| CPU-01 | Integer arithmetic and logic, 32-bit forms with sign extension | M | S0-CPU, R-SPEC-CPU |
| CPU-02 | 64-bit arithmetic and shifts | M | CPU-01 |
| CPU-03 | Multiply and divide with HI/LO and cycle counts | M | CPU-01 |
| CPU-04 | Branches, jumps, delay slot, likely branches | M | CPU-01 |
| CPU-05 | Loads and stores, all widths, alignment exceptions | M | CPU-01 |
| CPU-06 | Unaligned loads and stores (left/right forms) | M | CPU-05 |
| CPU-07 | Linked load and conditional store | S | CPU-05 |
| CPU-08 | Trap instructions, `SYSCALL`, `BREAK` | S | CPU-04 |
| CPU-09 | Exception entry and `ERET`, vectors, `BEV`, nested levels | M | CPU-04 |
| CPU-10 | CP0 register read/write masks | M | S0-CPU |
| CPU-11 | `Count`, `Compare`, timer interrupt, `Random` and `Wired` | M | CPU-10 |
| CPU-12 | Interrupt lines and masking | S | CPU-09 |
| CPU-13 | TLB entries, probe, read, write | M | CPU-10, R-SPEC-TLB |
| CPU-14 | Address translation, segments, 32- and 64-bit modes, TLB exceptions | L | CPU-13 |
| CPU-15 | Instruction and data caches, `CACHE` instruction | L | CPU-05 |
| CPU-16 | FPU register file, `FR` mode, moves and control registers | M | S0-CPU |
| CPU-17 | FPU arithmetic through `top-softfloat` | M | CPU-16, KERNEL-GAP G3 |
| CPU-18 | FPU conversions and rounding instructions | M | CPU-17 |
| CPU-19 | FPU compares and branches | S | CPU-17 |
| CPU-20 | FPU exceptions and unimplemented operation | M | CPU-17, R-SPEC-FPU |
| CPU-21 | Load interlock and CP0 hazard rules | M | CPU-05, CPU-10 |
| CPU-22 | Bus interface: requests, beats, timing hooks | M | S0-CPU |
| CPU-23 | Reset, soft reset, NMI | S | CPU-09 |
| CPU-24 | Disassembler | M | S0-CPU |
| CPU-25 | Test harness for self-judging test ROMs | M | CPU-09, machine M-03 |
| CPU-26 | Cycle-timing conformance against the optional timing tests | L | CPU-25 |

### 7.4 Shared floating point (SF, 4 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| SF-01 | Lift the V810 arithmetic into `top-softfloat` | M | KERNEL-GAP G3 |
| SF-02 | Double precision | M | SF-01 |
| SF-03 | Rounding modes, flags, conversions to 32- and 64-bit integers | M | SF-01 |
| SF-04 | Cross-check against a published IEEE test-vector set | M | SF-02, SF-03 |

### 7.5 RSP (RSP, 16 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| RSP-01 | Scalar core: arithmetic, branches, loads and stores in DMEM | M | S0-RSP, R-SPEC-RSP |
| RSP-02 | SP registers, status set/clear bits, halt, break, single step | M | S0-RSP |
| RSP-03 | SP DMA with RDRAM, length and skip fields | M | RSP-02 |
| RSP-04 | Vector register moves and control registers | S | S0-RSP |
| RSP-05 | Vector loads | M | RSP-04 |
| RSP-06 | Vector stores | M | RSP-04 |
| RSP-07 | Multiply family and accumulator | L | RSP-04 |
| RSP-08 | Multiply-accumulate family | M | RSP-07 |
| RSP-09 | Add, subtract, carry, absolute value | M | RSP-04 |
| RSP-10 | Compares, clips and merge | M | RSP-09 |
| RSP-11 | Logic and accumulator read | S | RSP-04 |
| RSP-12 | Reciprocal and inverse square root with tables | M | RSP-04, U-5120 |
| RSP-13 | Reserved scalar opcodes | M | RSP-07, U-5121 |
| RSP-14 | Timing: instruction rate, interleave quantum, DMA overlap | M | RSP-03 |
| RSP-15 | Disassembler | S | S0-RSP |
| RSP-16 | Conformance on the RSP test ROMs | L | RSP-01..13, CPU-25 |

### 7.6 RDP (RDP, 26 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| RDP-01 | DP interface registers, command fetch from RDRAM and DMEM | M | S0-RDP |
| RDP-02 | Command decode into typed commands | M | S0-RDP, R-SPEC-RDP-CMD |
| RDP-03 | State commands: colours, scissor, other modes, combine | M | RDP-02 |
| RDP-04 | Texture memory, tile descriptors, set image | M | RDP-02 |
| RDP-05 | Load block, load tile, load palette | L | RDP-04 |
| RDP-06 | Edge walker | L | RDP-02, R-SPEC-RDP-PIPE |
| RDP-07 | Coverage computation | L | RDP-06 |
| RDP-08 | Span attribute interpolation (shade, texture, depth) | L | RDP-06 |
| RDP-09 | Perspective correction | M | RDP-08 |
| RDP-10 | Texel fetch, all formats and sizes | L | RDP-04 |
| RDP-11 | Texture filter: point, three-sample, average | M | RDP-10 |
| RDP-12 | Level of detail, detail and sharpen | M | RDP-11 |
| RDP-13 | Colour-space conversion and chroma key | M | RDP-11, U-5137 |
| RDP-14 | Colour combiner, one and two cycles | L | RDP-08, RDP-11 |
| RDP-15 | Blender, fog, coverage modes | L | RDP-14, RDP-07 |
| RDP-16 | Alpha compare and dither patterns | M | RDP-14 |
| RDP-17 | Depth: compression, compare modes, delta | L | RDP-08 |
| RDP-18 | Frame buffer formats and hidden bits | M | RDP-15 |
| RDP-19 | Fill mode | S | RDP-06 |
| RDP-20 | Copy mode | M | RDP-10 |
| RDP-21 | Rectangles | S | RDP-14 |
| RDP-22 | Sync commands, busy flags and timing | M | RDP-01, U-5135 |
| RDP-23 | Worker-thread execution | L | RDP-15, KERNEL-GAP G4 |
| RDP-24 | Conformance harness against reference dumps | L | RDP-15, R-REF |
| RDP-25 | Texture-load edge cases | M | RDP-05, U-5136 |
| RDP-26 | Command-list capture format for tests and the debugger | M | RDP-02 |

### 7.7 Board interfaces (IO, 22 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| IO-01 | RDRAM with hidden bits, Expansion Pak, dirty pages | M | S0-FAM |
| IO-02 | RI and RDRAM module registers as the boot code needs them | M | IO-01 |
| IO-03 | MI: mode, version, interrupt and mask | S | S0-FAM |
| IO-04 | Memory map and bus decode, open-bus values | M | S0-FAM |
| IO-05 | VI registers and line/field timing, interrupt | M | S0-FAM, R-SPEC-VI |
| IO-06 | VI scan-out, 16- and 32-bit, scaling | M | IO-05 |
| IO-07 | VI anti-alias and divot | L | IO-06 |
| IO-08 | VI de-dither, gamma, gamma dither | M | IO-06 |
| IO-09 | VI interlace and field output | M | IO-05, KERNEL-GAP G8 |
| IO-10 | AI: buffers, rate, interrupt, status | M | S0-FAM |
| IO-11 | AI output to the audio mixer with rate changes | M | IO-10 |
| IO-12 | PI registers and DMA with timing | M | S0-FAM |
| IO-13 | PI direct access and open bus | S | IO-12 |
| IO-14 | Cartridge: ROM, byte-order normalisation, header | M | S0-FAM |
| IO-15 | Cartridge SRAM and banked SRAM | S | IO-12 |
| IO-16 | FlashRAM | M | IO-12, R-SPEC-JOY |
| IO-17 | SI registers and DMA to PIF RAM | M | S0-FAM |
| IO-18 | PIF model: command byte, boot phase, reset button | M | IO-17, R-SPEC-PIF |
| IO-19 | CIC models and checksum; 6105 challenge | M | IO-18 |
| IO-20 | Boot with the real boot ROM | M | IO-18, CPU-09, KERNEL-GAP G10 |
| IO-21 | Direct boot from the documented state | M | IO-19 |
| IO-22 | Save-type selection from the facts database | S | KERNEL-GAP G7 |

### 7.8 Joybus devices and paks (JOY, 12 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| JOY-01 | Frame parser: channels, skip and end markers, errors | M | S0-JOY |
| JOY-02 | Standard controller, stick range | S | JOY-01 |
| JOY-03 | Pak bus: address check, data CRC | S | JOY-01 |
| JOY-04 | Controller Pak with file storage | M | JOY-03 |
| JOY-05 | Rumble Pak | S | JOY-03 |
| JOY-06 | Transfer Pak registers and cartridge window | M | JOY-03 |
| JOY-07 | Transfer Pak holding a `top-gb` cartridge | L | JOY-06, KERNEL-GAP G6 |
| JOY-08 | EEPROM 4 and 16 kbit | S | JOY-01 |
| JOY-09 | Cartridge clock | M | JOY-01 |
| JOY-10 | Mouse | S | JOY-01 |
| JOY-11 | Nested connection model in the machine | L | KERNEL-GAP G6 |
| JOY-12 | Timing of joybus frames | M | JOY-01, U-5166 |

### 7.9 Machine, desktop and debugger (M, 20 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| M-01 | Scheduler glue: master tick, events, two domains | L | S0-MACH, KERNEL-GAP G1 |
| M-02 | Machine assembly and reset sequence | M | M-01, IO-04 |
| M-03 | Headless run of a test ROM with result capture | M | M-02 |
| M-04 | State and snapshots | L | M-02, KERNEL-GAP G9 |
| M-05 | Session, video and audio output | M | M-02, IO-06, IO-11 |
| M-06 | Controller routing and input | M | M-02, JOY-02 |
| M-07 | Persistent saves: cartridge, paks | M | M-04 |
| M-08 | Region and model selection | S | M-02 |
| M-09 | Desktop: system entry, firmware screen, options | M | M-05 |
| M-10 | Desktop: pak and Transfer Pak choosers | M | JOY-11 |
| M-11 | Debugger: processor, CP0, TLB, FPU views | M | CPU-24 |
| M-12 | Debugger: RSP views and microcode identification | M | RSP-15 |
| M-13 | Debugger: RDP command list and texture memory | L | RDP-26 |
| M-14 | Debugger: VI, DMA and joybus logs | M | M-02 |
| M-15 | Cheats (code formats of the period) | M | M-02 |
| M-16 | Achievements memory map | S | M-02 |
| M-17 | Movie and netplay determinism check | M | M-04 |
| M-18 | Locale strings | S | M-09 |
| M-19 | Compatibility notes and the boot-test list | M | M-05 |
| M-20 | Documentation: specs in the module headers reviewed against the R tickets | M | all R |

### 7.10 Play engines (PLAY, 14 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| PLAY-01 | Cached interpreter for the VR4300 | L | CPU-01..23, KERNEL-GAP G2 |
| PLAY-02 | VR4300 recompiler front end | XL | PLAY-01 |
| PLAY-03 | Fast memory access and TLB in generated code | L | PLAY-02 |
| PLAY-04 | Exceptions and interrupts inside blocks | L | PLAY-02 |
| PLAY-05 | FPU in generated code, equal to `top-softfloat` | L | PLAY-02, SF-04 |
| PLAY-06 | Code invalidation on writes and on `CACHE` | M | PLAY-02 |
| PLAY-07 | Cached interpreter for the RSP | M | RSP-16 |
| PLAY-08 | RSP recompiler front end with vector instructions | XL | PLAY-07 |
| PLAY-09 | Equivalence harness: Play against Exact per block | L | PLAY-02 |
| PLAY-10 | Play scheduling quantum and idle-loop detection | M | M-01 |
| PLAY-11 | GPU RDP, Metal | XL | RDP-24, KERNEL-GAP G5 |
| PLAY-12 | GPU RDP equality harness | L | PLAY-11 |
| PLAY-13 | GPU VI filters | M | PLAY-11, IO-08 |
| PLAY-14 | Optional HLE of common microcodes, proven against LLE | XL | RSP-16, PLAY-09 |

### 7.11 64DD (DD, 8 tickets)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| DD-01 | Drive registers and interrupt | M | R-SPEC-DD, IO-12 |
| DD-02 | Disk image format, zones, system area | L | R-SPEC-DD |
| DD-03 | Read path with timing | M | DD-01, DD-02 |
| DD-04 | Write path and save of the writable area | M | DD-03 |
| DD-05 | Drive clock | S | DD-01 |
| DD-06 | Boot with the drive ROM | M | DD-03, KERNEL-GAP G10 |
| DD-07 | Cartridge plus expansion disk | M | DD-06 |
| DD-08 | Desktop: disk slot and swap | M | DD-06 |

Total: 170 tickets (14 research, 8 skeleton, 26 processor, 4 floating point,
16 RSP, 26 RDP, 22 board, 12 joybus, 20 machine, 14 Play, 8 64DD), plus the
foundations of section 4. Without Play and the 64DD: 148.

Order: R and S0 first; then CPU, RSP, RDP and IO in parallel (they meet only
at the machine); JOY and M when IO-04 exists; PLAY after the exact engines
pass their conformance; DD last.

## 8. Risks

1. **Speed.** Exact will not reach real time; Play depends on two shared foundations (recompiler, GPU renderer) that do not exist. Until they do, the family is a reference machine that runs slowly. Mitigation: the software RDP on worker threads and a cached interpreter come first and already help.
2. **RDP exactness is a large research task.** The pixel rules are documented by the community but spread over several sources, and none covers them all. Mitigation: ticket R-SPEC-RDP-PIPE collects the rules, from the documents and by reading the reference, and writes them in our own words before the implementation; conformance dumps catch errors.
3. **FPU and cycle-timing corner cases** (unimplemented operation, CP0 hazards) are where accurate emulators still differ. Mitigation: hardware-verified test ROMs decide; anything else is an unknown.
4. **Play equal to Exact** is a promise that needs a harness before the first recompiled block ships, or divergence is found by players.
5. **Firmware and media availability.** The firmware pool has no PIF image; the 64DD ROM and disks are rare. Mitigation: direct boot (D9); 64DD last.
6. **Memory and state size.** 8 MiB plus caches of generated code make rewind and netplay snapshots expensive.
7. **Numbers in hardware.md are mostly recalled.** A wrong recalled value that reaches code unverified is the classic silent error. Mitigation: every R ticket re-reads its source before the matching implementation ticket starts; the skeleton marks each constant with its confidence.
