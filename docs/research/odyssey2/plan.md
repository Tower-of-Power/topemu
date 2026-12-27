<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey² / Philips Videopac: plan

- **Date:** 2026-12-23
- **Slug:** `odyssey2`. Unknowns: U-4180..U-4239.
- **Input:** [research note](README.md). Section numbers below refer to it.
- **Status:** in execution. Epic
  [#2882](https://github.com/Tower-of-Power/topemu/issues/2882); the M1
  tickets that need no kernel number are its sub-issues. CPU0 is merged.

## 1. Goal and scope

Run the cartridge library of the Odyssey² family on its real firmware, with
the picture, the sound and the collisions decided by a dot-exact model of the
video chip and a cycle-exact model of the 8048.

| Milestone | Content |
|---|---|
| **M1: base console** | Odyssey² (NTSC, 8244), Videopac G7000 (PAL, 8245), Philips C52 (its own firmware), the **Brazilian Philips Odyssey** (model tag, Brazilian names in the library), all standard cartridge boards, keyboard, joysticks, debugger, desktop |
| **M2: add-ons** | The Voice (SP0256), 12/16 KiB and data-readable cartridge boards, the chess module |
| **M3: Videopac+** | G7400 and Jopac JO7400: EF9340/EF9341 layer, extra RAM, its firmware, enhanced cartridges |

The Videopac+ is in scope because it is a console model; it is last because
it adds a chip and a board variant and changes nothing below it. Out of
scope: the C7420 Home Computer Module (a computer add-on with its own
processor and BASIC), the unreleased Odyssey³, artwork of overlays and game
boards (user-supplied images at most).

## 2. Decisions

| # | Decision | Alternative rejected, and why |
|---|---|---|
| D1 | **Reference emulator: MAME** (`odyssey2`, `videopac`, `videopacp` and relatives) is the contract where documents are silent; **O2Hawk** is the comparison. The guardian adds the row to CLEAN-ROOM.md with a pinned commit. | O2EM: plays recorded samples for the Voice and other developers do not treat it as hardware-accurate (section 6). |
| D2 | **Firmware is required**, identified by SHA-1 per model. No high-level replacement. | A replacement firmware: cartridges call firmware routines by address and rely on its interrupt handlers, and the keyboard and joysticks can only be read by code running from the internal ROM (section 2.5). |
| D3 | **One processor crate, `top-mcs48`,** with profiles for the 8048, 8035, 8049 and 8039 (they differ in ROM and RAM size). It advances **one machine cycle at a time** and reports the bus activity of that cycle, so the board can place the `MOVX` strobe against the video chip's dot clock. | Stepping whole instructions: a two-cycle `MOVX` would land up to one cycle (10 dots) away from its real position, which is the accuracy this plan is about. |
| D4 | **One family time domain with a region-local rate.** The video chip works in half dots, and an NTSC line has 455 of them. NTSC: 3 ticks per crystal period (21,477,272.7 Hz), so oscillator = 4 ticks, machine cycle = 60, half dot = 3, line = 1,365. PAL: 2 ticks per crystal period (35,468,950 Hz), so oscillator = 6, machine cycle = 90, half dot = 5, line = 2,280. The C52 is PAL with a 17.812 MHz crystal. Every edge is an integer. | Reusing another family's grid: no existing grid makes the PAL ratios integer, and domain ids are append-only. |
| D5 | **One video chip crate, `top-i8244`,** with two profiles (8244, 8245). It is advanced per chip clock and produces two picture samples per clock (the half-pixel sprite shift). Collisions, overlap and the beam registers come from the same per-dot evaluation. | A line renderer that latches registers per line: wrong for mid-line colour changes and for collision timing, which the library uses. |
| D6 | **Exact is the only execution profile at first.** The machine has 358 thousand machine cycles and 3.6 million dots per second; the exact model is expected to be far above the speed target. The [PERF workloads](../../tools/top-bench.md#odyssey-and-videopac-g7400) measure it on Shiki (N100) to settle whether a Play engine is needed (measurement pending). | Writing a Play renderer up front: cost without evidence of need. |
| D7 | **The Voice is a real SP0256 model** (`top-sp0256`) running its speech ROMs, plugged between console and cartridge as a part. | Sample playback: needs recordings that are neither hardware nor ours, and cannot run a cartridge's own speech ROM. |
| D8 | **Cartridge boards are explicit types** chosen by the game database and, for unknown dumps, by size: standard (P1 b0/b1 banks of 2 KiB), A10-decoding (3 KiB banks), data-readable 4 KiB, latched 12/16 KiB, and the homebrew large board. | One "generic" board with heuristics: the latched and data-readable boards cannot be told from size alone. |
| D9 | **The Brazilian Philips Odyssey is its own model** with the North American board behaviour and firmware hash until U-4180 is measured. The library shows Brazilian release names for that model. | Treating it as an alias of the North American model: the product should show the console the owner's country had, and a measured clock difference would then need a state-format change. |
| D10 | **The chess module is a cartridge-slot part** that contains the existing `top-z80` core, its ROM and RAM and the two latches. | A high-level chess engine: not the hardware. |
| D11 | **The G7400 is a board variant, not a new family.** `top-ef934x` is a separate chip crate; the board mixes its picture behind the 8245's by the transparency mask. | A separate family: it shares every other component and the library. |
| D12 | **Processor tests are our own vectors**, generated per opcode from the Intel manual, and a differential trace against the reference emulator. | Waiting for a public single-step suite: none exists for the MCS-48. |
| D13 | **Names:** family crate `top-odyssey2`, machine crate `top-machine-odyssey2`, machine tag `ODY2`, locale file `odyssey2.ftl`, debugger family file `odyssey2.rs`. | — |

## 3. Crate map

| Layer | Crate | Content | State |
|---|---|---|---|
| chip | `top-mcs48` | Intel MCS-48 processor: instruction table, machine-cycle execution, timer/counter, interrupts, ports, internal RAM | new (phase 3 of this run) |
| chip | `top-i8244` | Intel 8244/8245: registers, raster, objects, collisions, sound | new |
| chip | `top-sp0256` | General Instrument SP0256 speech processor | written once for all systems by the Intellivision work, reused here (M2) |
| chip | `top-ef934x` | Thomson EF9340/EF9341 | new (M3) |
| chip | `top-z80` | Chess module processor | exists |
| family | `top-odyssey2` | Board: port wiring, `MOVX` decode, external RAM, keyboard matrix, joysticks, cartridge boards, models and profiles, timing constants, the Voice and chess parts, the G7400 variant | new |
| machine | `top-machine-odyssey2` | Assembly, exact run loop, state, session glue, video and audio output, input | new, modelled on `top-machine-a8` |
| shared | `top-state`, `top-time`, `top-bus`, `top-audio`, `top-cart`, `top-content`, `top-host-api`, `top-session` | as today | exist |

Dependencies: `top-odyssey2` → `top-mcs48`, `top-i8244`, `top-sp0256`,
`top-ef934x`, `top-z80`, `top-cart`, `top-state`. `top-machine-odyssey2` →
`top-odyssey2`, the chips, `top-audio`, `top-bus`, `top-cart`, `top-core`,
`top-state`, `top-time`.

## 4. Work breakdown

Sizes: S (under a day of thread time), M, L. "Needs" lists the tickets that
must be merged first. Tickets marked R read documents and the reference
emulator and write down the behaviour; the same thread may implement it. No
code is copied or transliterated.

| # | Ticket | Size | Needs |
|---|---|---|---|
| 1 | R-REF: reference row in CLEAN-ROOM.md, pinned commits, oracle recipe (headless reference runs, trace format) | S | — |
| 2 | R-VDC (R): obtain the Intel 8244/8245 data sheet and a service manual; specify raster geometry, priority, pulses, write latency, collisions, overlap, sound and palette (U-4182 to U-4191) in the `top-i8244` header | L | 1 |
| 3 | R-CPU (R): read the MCS-48 timing figures as images; settle strobe states, sample points and the manual's open points (U-4199 to U-4203) in the `top-mcs48` header | S | 1 |
| 4 | CPU0: `top-mcs48` skeleton: instruction table, registers, state, per-cycle interface | M | — (this run) |
| 5 | CPU1: compile, lint, unit tests per opcode, vector generator | M | 4 |
| 6 | CPU2: strobe placement, interrupt and T1 sampling, timer edge cases from ticket 3 | M | 3, 5 |
| 7 | VDC0: `top-i8244` skeleton: register types, timing constants, state, character table | M | — |
| 8 | VDC1: raster counters, blanking, `INT` and T1 outputs, beam registers, status | M | 2, 7 |
| 9 | VDC2: background, grid, dots, fill, colours and luminance | M | 8 |
| 10 | VDC3: sprites | S | 8 |
| 11 | VDC4: characters, quads, overlap | L | 8 |
| 12 | VDC5: collisions | M | 9, 10, 11 |
| 13 | VDC6: sound shift register, noise, sound interrupt, output to `top-audio` | M | 8 |
| 14 | BOARD0: `top-odyssey2` skeleton: models, port wiring, `MOVX` decode, external RAM, keyboard matrix, joysticks, timing | M | 4, 7 |
| 15 | CART1: standard and A10-decoding boards, dump layouts, identification | S | 14 |
| 16 | FW: the [eight image identities](README.md#27-firmware) were measured from the owner's collection. Slots cover all six boards and optional Voice. Hardware provenance remains open in U-4180, U-4195 and U-4207. | S | 14 |
| 17 | MACH0: `top-machine-odyssey2`: assembly, exact run loop, state, video and audio out | L | 6, 8, 14 |
| 18 | INT: integration with numbers from the guardian: time domain, workspace members, core and facade registration, schema lock, standalone identities | M | 17 |
| 19 | SESSION: session, save states, input mapping, joystick swap, cheats and achievement memory map. Done | M | 18 |
| 20 | DESK: desktop entry, models, keyboard panel on screen, locale strings. The entry launches the four base models with one keyboard layout. An original-firmware run remains to be demonstrated. | M | 19 |
| 21 | DB: the [cartridge catalogue](../../../crates/top-content/data/odyssey2.toml) groups regional releases and their product numbers by program SHA-1 (ADR-0077). It records boards, Voice support, Videopac+ enhancements or requirements and pin B where documented. A translated title alone cannot establish a shared program. Regional display names, including Portuguese names for Brazil, come from the separate games database (ADR-0066 §2.14, KERNEL-GAP 3). | M | 15 |
| 22 | DBG: debugger family extension (section 7) and MCS-48 disassembler. In: disassembly, breakpoints, watchpoints, steps, edits, breakpoints per cartridge bank, registers, memories, the processor page (register banks, stack as return addresses, timer, interrupts, ports, bank), the video chip page, the register write log and the picture of its objects | M | 19 |
| 23 | PAL: G7000 and C52 profiles, 8245 raster, palette. In: both PAL consoles match MAME instruction by instruction on the board programs and dot by dot on whole pictures (README section 8). The colour values stay open in U-4185 | M | 17 |
| 24 | BR: the Brazilian model has its own tag, localized PAL-M label and library view. North American timing and firmware remain provisional (U-4180). | S | 20, 21 |
| 25 | CART2: data-readable, latched 12/16 KiB and homebrew boards (U-4194). All are in: the homebrew board is the A10-decoding one with 4 KiB banks | M | 15 |
| 26 | VOICE1: The Voice on `top-sp0256`: strobe, reset, T0 and the map of the speech ROMs are in `top-odyssey2` | S | 1 |
| 27 | VOICE2: the slot module, SP0256, mix and state are in. The front end checks the two module ROMs and accepts the cartridge's own speech ROM as a separate attachment (#4195). The debugger shows reset, T0 and the serial ROM position. Crystal and level await hardware confirmation (U-4196). | M | 17, 26 |
| 28 | CHESS: chess module part (`top-odyssey2::chess` and `top-machine-odyssey2` with `top-z80`) is in from the pinned reference; schematic confirmation remains open (U-4197) | M | 17 |
| 29 | PLUS1: `top-ef934x` from the data sheet | L | 1 |
| 30 | PLUS2: G7400 and Jopac board variant: chip select, transparency mask, extra RAM, keyboard, firmware (U-4198) | M | 23, 29 |
| 31 | PERF: [Exact session costs and the Play decision](../../tools/top-bench.md#odyssey-and-videopac-g7400) (Shiki CPU 3 measurement pending) | S | 19 |
| 32 | CHECK: general check of everything written without builds: compile, lint, tests, goldens against the oracle | M | all of M1 |

M1 = tickets 1 to 24, 31, 32. M2 = 25 to 28. M3 = 29, 30.

## 5. Foundations needed from the shared architecture

Each item is something this family cannot decide alone.

- **KERNEL-GAP 1: time domain id.** A new `DomainId` for the family grid of
  D4 (region-local rate). Assigned by the guardian at integration.
- **KERNEL-GAP 2: pass-through parts outside the Mega Drive.** The Voice sits
  between console and cartridge, forwards the cartridge, listens to bus
  writes, drives T0 and takes an extra ROM from the cartridge; the chess
  module occupies the slot with its own processor. ADR-0041 defines this
  for the Mega Drive tower only. The family needs the same contract
  (part with a state chunk, a clocked device, an audio source, a slot it
  re-exposes) for a second family.
- **KERNEL-GAP 3: regional release names in the library.** One dump can be
  the North American, European and Brazilian release under three names.
  Decided in ADR-0066 §2.14, built in its step 11, of which this family is
  the first user. The first region with a name counts, in this order:
  Odyssey² USA, Europe; G7000 Europe, USA; C52 France, Europe, USA;
  Brazilian Odyssey Brazil, USA, Europe (its catalogue numbers are the
  American ones and its names are translated from them).
- **KERNEL-GAP 4: a console keyboard as an input device.** A 48-key membrane
  matrix that most titles need for game selection: host keyboard mapping, a
  touch or pointer panel on screen, and controller shortcuts for the digits.
  The XEGS keyboard path is the model; confirm it is not specific to that
  family.
- **KERNEL-GAP 5: video standard tag for PAL-M.** 60 Hz scanning with PAL
  colour. Only presentation uses it (composite filters, the region label),
  but the host contract needs the third value.
- **KERNEL-GAP 6: firmware inside a processor.** The firmware image is the
  8048's mask ROM. Firmware slots must accept an image that is handed to a
  chip profile instead of mapped on a bus; likely already possible, to be
  confirmed at integration.

## 6. Execution profiles

- **Exact (reference, always present):** the processor advances one machine
  cycle (60 or 90 ticks); the video chip advances per chip clock inside it;
  the board samples `INT` and T1 at the manual's sample points and applies a
  `MOVX` write at its strobe tick. The Voice and the chess processor are
  clocked devices on the same grid, with their own crystals as rationals.
- **Play:** none planned (D6); decision pending locked release measurements
  of the [PERF workloads](../../tools/top-bench.md#odyssey-and-videopac-g7400)
  on Shiki (Intel N100). If a need appears, the first candidate is idle-loop
  skipping while the firmware waits on T1 and nothing can change, with Exact
  as the proof.

## 7. Debugger and desktop

Debugger (family file `odyssey2.rs`, never on `Probe`):

- 8048: registers (A, PC, PSW fields, F1, memory bank flag, timer,
  prescaler), both register banks, the stack as return addresses, internal
  RAM, port latches and pins, interrupt state; disassembly with the bank and
  page rules; breakpoints on program address per cartridge bank.
- Video chip: object list (sprites, characters, quads with decoded
  character and position), grid view, the collision mask and result with
  the pairs that set it, beam position, a picture overlay that marks object
  classes per dot, register write log with the dot of each write.
- Watchpoints on `MOVX` by target (video chip, RAM, add-on), on port writes
  and on bank changes. Sound: shift register contents and rate.
- The Voice: current bank and phrase, load-request line. Chess module: its
  processor through the existing Z80 debugger.

Desktop:

- One system entry with models (Odyssey² North America, Videopac G7000,
  Philips C52, Philips Odyssey Brazil, later Videopac+ G7400 and Jopac).
- Keyboard panel on screen with the membrane layout of the selected model;
  the host keyboard types on it directly. One-press joystick swap.
- Library with regional names (KERNEL-GAP 3) and badges for the Voice and
  Videopac+ titles. Parts: the Voice and the chess module in the slot view.
- Firmware page: which dump each model needs, by SHA-1.

## 8. Risks

1. **No manufacturer data sheet for the video chip and no hardware test
   suite.** Raster geometry, write latency and collision timing rest on
   enthusiast documents and on the reference emulator. Ticket 2 exists to
   find the data sheet; every unknown it cannot settle stays visible in the
   chip header, and the owner has no console to measure.
2. **The processor is written from a manual read as text.** The timing
   figures (strobe states, sample points) were not readable; ticket 3 reads
   them as images before ticket 6 fixes the cycle model. Until then the
   strobe positions are constants with an unknown beside them.
3. **The Voice needs material nobody publishes by hash.** The SP0256
   controller is documented, but the speech ROMs are dumps without a
   documented checksum, and the mix level and crystal are unknown (U-4196).
4. **The Brazilian console is undocumented at board level** (U-4180). The
   model ships with North American behaviour and may need a clock correction
   later.
5. **Clean room.** The reference emulator is the contract and may be read
   by whoever implements; its code is never copied or transliterated. What
   was read is cited in the chip headers.
6. **The machine is not assembled yet.** The chip and board crates build and
   pass their own tests, but nothing has run the firmware; the machine crate
   waits for the family's time domain.
