<!-- SPDX-License-Identifier: MPL-2.0 -->
# Tiger Game.com: implementation plan

- Date: 2026-12-23
- Slug: `gamecom`
- Input: [the research note](README.md)
- Unknown range: U-4420..U-4479
- Status: in progress. Epic: #2907, with 23 sub-issues for research, the processor, the
  peripherals and the board. The current state is in §10.

## 1. Decisions

| # | Decision | Rejected alternative |
|---|---|---|
| D1 | The reference emulator is MAME's driver for this console, adopted as `single-source (MAME)` wherever documents are silent. A research ticket reads it and writes the spec into the module headers; the same agent may implement. | Wait for the datasheet or for hardware. Policy says an unknown never blocks. |
| D2 | The processor core is its own chip crate, `top-sm85`. The on-chip peripherals are a second chip crate, `top-sm8521`. | One crate for the whole microcontroller. The core is common to a Sharp series and is testable alone; the peripherals are specific to this part. |
| D3 | The general registers are not CPU state. The core reads and writes them through its bus, at `RP * 8 + n`, on every use. | A cached copy in the CPU with write-through. It goes stale when the program changes the register pointer or writes the same RAM by address, and both are normal on this core. |
| D4 | The core runs one instruction per step and reports each memory access to the board in order, with the instruction's cycle count. | A per-cycle proposal machine as in `top-sm83`. No document gives bus-level timing inside an instruction, so there is nothing exact to model. Revisit if the DMA unit turns out to steal cycles mid-instruction (U-4433). |
| D5 | [ADR-0052 §2](../../adr/0052-gamecom-family.md) sets one tick to half a main period. A system-clock cycle takes 4, 8, 16, 32 or 64 ticks on the main clock, or 1,350 ticks on the sub-clock. | A whole main period would put every other sub-clock edge between ticks. A system-clock tick would change length with the divider. |
| D6 | The main crystal is one named constant, taken from the reference until U-4420 is measured. | Hard-code a frequency in several places. |
| D7 | The decode table starts from the community first-byte map, marked `single-source`. A form whose operands are not established decodes to an explicit `Undocumented` entry, which stops with a diagnostic. It is never guessed. | Fill the gaps by analogy with other rows. |
| D8 | An opcode with no instruction raises the illegal-instruction non-maskable interrupt, as the data book says the core does. | Treat it as a no-operation. |
| D9 | Both firmware images are required and identified by SHA-1. There is no high-level replacement. | A replacement kernel. The system calls are not documented. |
| D10 | One machine with a model option: `Original` (two slots) or `PocketPro` (one slot). The light of the lit Pocket Pro is a presentation option. | Two families. Nothing found says the electronics differ (U-4460). |
| D11 | A cartridge is plain ROM mirrored up to 2 MiB. Each slot is a connector of the same type. Cartridges change only with the power off, until a document says the console allows more. | Hot swap by default. |
| D12 | The touch panel is a pointer input that the board turns into one of 12 x 10 zones. The host side uses the project's shared pointer mapping (KERNEL-GAP 1). | Map zones to keys only. Several built-in applications need a position. |
| D13 | Video output is the exact 200 x 160 picture in four shade indices. The LCD tint and any ghosting are presentation options applied by the host. | Bake a blur or a tint into the core's output. |
| D14 | Audio is mono. Writes to the sound registers and to the DAC register are time-stamped in ticks and resampled by `top-audio`. | Sample once per frame. Most titles play samples through the DAC register, so write timing is the sound. |
| D15 | The UART is modelled to its pins. Two consoles link through the multi-machine bench later. The modem and the PC kit are not emulated; their cartridges start and find nothing connected. | A fake modem or a text gateway. |
| D16 | Console RAM kept by the lithium cell is saved per console, not per cartridge. | Lose high scores and the phone book between sessions. |
| D17 | The calendar runs from the emulated sub-clock. The core never reads host time; the user sets the date in the firmware, and it persists with D16. | Seed from the host clock inside the core, which breaks determinism. |
| D18 | Only the Exact profile. An 8-bit core at about 5.5 MHz with a 200 x 160 screen costs little; a Play profile is added only if measurement asks for one. | Design a fast engine now. |
| D19 | With no test ROM in existence, the project writes its own instruction tests from the data book's semantics, and a non-implementing agent compares traces with the reference. A program for a flash cartridge follows for a hardware owner. | Rely on games booting. |

## 2. Crate map

| Crate | Layer | Content | Depends on |
|---|---|---|---|
| `top-sm85` | chip | SM85CPU: state, register window access, addressing modes, decode table, execution, interrupts, standby, disassembler. | `top-state` |
| `top-sm8521` | chip | Register file `0010h..007Fh`, clock control and prescalers, interrupt controller, MMU, timers, clock timer, watchdog, LCD controller, DMA, sound generator, UART, ports. | `top-state` |
| `top-gamecom` | family | Board: memory map and bus decode, internal and external ROM, slots and cartridges, keys, touch grid, battery RAM, serial connector, model profiles, `MACHINE_TAG`. | `top-sm85`, `top-sm8521`, `top-state` |
| `top-machine-gamecom` | machine | Assembly: run loop, video and audio out, state chunks, session hooks. | the three above, `top-core`, `top-time`, `top-state` |

All four crates enter the workspace through `crates/*`. The architecture lint reads
`[package.metadata.top-arch]` from each manifest. Consumers use `top_systems::gamecom`
for both models. The facade exposes `GamecomTimebase` (domain 19), the LCD source
(24), the panel dimensions and the nominal picture duration. The machine tag is
`GCOM` and the family layouts live in `schemas/gamecom.lock`.

## 3. Unknown numbers

| Range | Component |
|---|---|
| U-4420..U-4429 | Clock and core: 4420 crystal and selected divider; 4421 instruction cycle counts; 4422 opcode forms not established; 4423 flag results of DA, MULT, DIV and word operations; 4424 illegal-instruction trap details; 4425 interrupt sources, vectors, priority and the mask table; 4426 register-file layout and RAM size of this part; 4427 HALT and STOP wake-up. |
| U-4430..U-4439 | Video: 4430 LCD timing and refresh; 4431 frame-buffer layout; 4432 grey generation and contrast; 4433 DMA modes and cycle stealing. |
| U-4440..U-4444 | Audio: 4440 wave channels and frequency formula; 4441 noise generator; 4442 DAC level, mixer and output filter. |
| U-4445..U-4449 | Input: 4445 touch grid scan; 4446 key matrix. |
| U-4450..U-4454 | Media: 4450 slot select, header and validation; 4451 battery RAM size and mapping; 4452 contents of the serial-kit cartridges. |
| U-4455..U-4459 | Serial: 4455 UART settings, link wiring and protocols. |
| U-4460..U-4469 | Models and firmware: 4460 Pocket Pro differences; 4465 firmware revisions. |
| U-4470..U-4479 | Free. |

## 4. Work breakdown

In dependency order. Sizes: S (a session), M (a day of agent work), L (several). `needs` names
the tickets that must be merged first.

### Research

| Id | Ticket | Size | Needs |
|---|---|---|---|
| R-DS | Obtain the SM8521 datasheet and the SM8500 instruction manual; write the peripheral register map and the official opcode map into the two chip headers. | M | - |
| R-REF | Reference reading: confirm the opcode map, cycle counts, flag rules and each peripheral against the reference; record divergences from the data book. | L | - |
| R-BOARD | Board spec: key matrix, touch scan, slot select, banking, cartridge header and validation, battery RAM. | M | R-REF |
| R-FW | Firmware entries by hash in the firmware pool manifest and the family firmware class. | S | - |

### Processor (`top-sm85`)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| CPU0 | Skeleton: state, register window, bus trait, flags, decode table. | M | - |
| CPU1 | Addressing modes, byte moves and byte arithmetic and logic. | M | CPU0 |
| CPU2 | Word arithmetic and logic, MULT, DIV, DA, EXTS. | M | CPU1 |
| CPU3 | Bit instructions, bit branches, rotates and shifts. | M | CPU1, R-REF |
| CPU4 | Control flow, stack, interrupts, HALT, STOP, the illegal-instruction trap. | M | CPU1 |
| CPU5 | Cycle counts and the prefetch overlap. | M | CPU4, R-REF |
| CPU6 | Disassembler. | S | CPU0 |
| CPU7 | Instruction tests written from the data book semantics, with a generator. | M | CPU2, CPU3, CPU4 |

### Microcontroller peripherals (`top-sm8521`)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| MCU0 | Skeleton: register file map and state. | M | R-DS or R-REF |
| MCU1 | Clock control and the two prescalers. | S | MCU0 |
| MCU2 | Interrupt controller: enables, flags, levels, vectors. | S | MCU0 |
| MCU3 | MMU. | S | MCU0 |
| MCU4 | Timers, clock timer, watchdog. | M | MCU1, MCU2 |
| MCU5 | LCD controller: timing and scan-out of the frame buffer. | L | MCU1, MCU2 |
| MCU6 | DMA unit. | M | MCU5 |
| MCU7 | Sound generator: wave channels, noise, DAC register. | M | MCU1 |
| MCU8 | UART. | S | MCU1, MCU2 |
| MCU9 | Parallel ports. | S | MCU0 |

### Board (`top-gamecom`)

| Id | Ticket | Size | Needs |
|---|---|---|---|
| BRD0 | Skeleton: memory map, bus decode, model profiles, slots. | M | CPU0, MCU0 |
| BRD1 | Cartridge: mirroring, header, icon, validation facts. | S | BRD0, R-BOARD |
| BRD2 | Keys and the touch grid. | S | BRD0, R-BOARD |
| BRD3 | Battery RAM and its persistence. | S | BRD0 |
| BRD4 | Serial connector. | S | BRD0, MCU8 |

### Machine, session, desktop

| Id | Ticket | Size | Needs |
|---|---|---|---|
| MAC0 | Assembly: run loop, video out, audio out. | L | BRD0, CPU5, MCU5, MCU7 |
| MAC1 | Savestate identity: chunks, schema lock, standalone ids. | M | MAC0 |
| MAC2 | Integration: workspace members, `DomainId`, facade, lint table. Numbers from the guardian. | S | MAC0 |
| MAC3 | Milestone: the firmware reaches its menu. | M | MAC2, R-FW, BRD1, BRD2 |
| SES0 | Session and content identification (`.tgc`, `.bin`, hash). | M | MAC2 |
| SES1 | Input mapping, with the pointer driving the touch grid. | M | SES0, KERNEL-GAP 1 |
| DESK0 | Desktop entry, library, `gamecom.ftl`, settings (model, LCD tint). | M | SES0 |
| DESK1 | Second cartridge slot in the interface. | S | DESK0, KERNEL-GAP 3 |
| DBG0 | Family debugger extension: CPU with its register window, register file, memory, breakpoints, trace. | M | SES0, CPU6 |
| DBG1 | Viewers: frame-buffer pages, MMU map, sound channels and DAC. | M | DBG0 |

### Later

| Id | Ticket | Size | Needs |
|---|---|---|---|
| LINK | Two consoles on the bench through the serial port. | M | BRD4, ADR-0040, U-4455 |
| PERF | Measure the Exact profile; decide whether Play is needed. | S | MAC3 |
| HW | Test program for a flash cartridge: instruction timing, LCD rate, touch grid, key matrix. | M | CPU7 |

40 tickets.

## 5. Foundations needed from the shared architecture

- **KERNEL-GAP 1: pointer input as a machine port.** The touch panel needs "pressed at (x, y)
  in screen pixels, or not pressed". The project already carries that shape as
  `top_host_api::GunInput` (`x`, `y`, `offscreen`, `buttons`), filled from the host pointer in
  `top-runtime`'s input module and consumed by the Mega Drive, 8-bit Sega and SNES light guns.
  This plan asks for that mapping to be the one shared pointer contract, with a name that is not
  gun-specific and a declared surface (the emulated picture), so that light guns, the graphics
  tablet the 8-bit Sega peripherals work adds, and this touch panel all use it. This family does
  not invent a second mapping: SES1 waits for it.
- **KERNEL-GAP 2: console memory that outlives the cartridge.** Save data sits in the console,
  not in a cartridge. The session needs a persistent block keyed by the machine, not by the
  content. The Neo Geo Pocket persistence is the nearest existing case and should be generalised
  instead of copied.
- **KERNEL-GAP 3: several media slots of one kind on one machine.** The first model takes two
  cartridges at once and the firmware lets the user choose. Content launch, the library and the
  session identity assume one cartridge.
- Not gaps, only integration numbers: a `DomainId`, a machine tag, a schema lock family, a
  firmware class for an internal MCU ROM plus an external system ROM.

## 6. Execution profiles

Exact only (D18). The LCD follows its programmed timing on the grid of D5. The host
cuts a frame every 264,960 ticks (1,920/23 Hz), taking the last complete picture.
Each interval holds 575 samples at 48 kHz.

## 7. Debugger and desktop

- CPU view that shows R0..R15 through the current register pointer, PS0 fields and PS1 flags by
  name, and the 8- or 16-bit stack.
- Register-file view with names; memory views per space (RAM, video RAM, each ROM, each slot).
- MMU window map; frame-buffer pages as pictures; wave memory and the DAC stream.
- Desktop: one sidebar entry with a model setting; a stylus cursor over the picture; a touch-zone
  overlay as a developer option; LCD tint presets; firmware prompts by hash.

## 8. Risks

1. **The instruction manual is missing.** The data sheet of the exact part settles the
   peripherals (2026-12-24), but not the opcode map or the cycle counts. Those come from one
   emulator that calls its counts guesses. A wrong cycle table gives wrong pitch on every title, because sound
   is software-timed DAC output.
2. **Nothing can measure correctness.** No test ROM exists. Without a hardware owner and a flash
   cartridge, the result is "matches the reference", not "matches the console".
3. **Booting depends on undocumented firmware behaviour.** The launcher validates cartridges,
   scans the touch panel and uses the timers and the LCD controller in ways no document
   describes. MAC3 may stall on a single missing peripheral detail.

## 9. What needs a hardware owner

The eleven measurements in §17 of the research note. The first three in value: the crystal
(U-4420), instruction timing by a timer-based program (U-4421), and the LCD frame rate (U-4430).

## 10. State (2026-12-27)

Synthetic programs exercise both models through the public facade. Boot to the
firmware menu (MAC3) remains unverified.

SES0 uses the cartridge address of the header (board quirks 2 and 12) for
loose images and archive members. An unmarked image can be selected by
`.tgc`, a catalogue declaration or an explicit family choice. The runtime
checks each slot's length and SHA-256 against the supplied image before
firmware lookup (ADR-0066 §3.3). Recognition makes no claim about the
firmware's own validation (U-4450).

| Crate | Content | Missing |
|---|---|---|
| `top-sm85` | The whole instruction set except `2D` and `3D`, which stop with a diagnostic. Flags, cycle counts, interrupt entry, illegal-instruction entry, disassembler. | Generated tests (CPU7). |
| `top-sm8521` | Everything in the data sheet: register file, clocks and standby, interrupts, timers, clock timer, watchdog, MMU, LCD controller, DMA copy, wave channels, D/A register, UART, ports. | The sound of the noise channel (U-4441), the port interrupt (U-4428), the duration of a copy (U-4433). |
| `top-gamecom` | The bus with the core, peripherals and memories, cartridge slots, keys and touch on the ports, models, firmware by SHA-1. | Confirmation of the extent of battery RAM (U-4451). |
| `top-machine-gamecom` | The console on the kernel, time grid of ADR-0052, picture and sound streams, saved states. The session and runtime handle firmware checks, 48 kHz sound and console memory. | Input at a chosen tick, debugger stops and bus events. |


### What the reference read (R-REF) settled

The MAME driver was read at commit `43299ee947b34307404b8c726a19cefd1357d1ad`. Each fact taken
from it is marked `single-source (MAME)` in the module headers.

- U-4422, operand forms: the forms the homebrew notes left open are known, except `2D` and `3D`.
- U-4423, flags and byte order: known. Where MAME and the Sharp data book differ, the header of
  `top-sm85` lists the difference and the choice.
- U-4421, cycle counts: **still open.** MAME has a count for every form but calls its counts
  guesses and says that the system runs too slowly. The crate uses them as named tables.

### What the data sheet settled

Sharp's SM8521 data sheet was obtained on 2026-12-24. It replaced a reading taken from MAME in
these places:

- timers count the main oscillator, not the system clock;
- a clock selection counts at the STOP instruction, not at the register write;
- the LCD timing has a formula, which gives 83.5 Hz at the values software writes (U-4430);
- the clock timer counts seconds, also in minute mode;
- wave samples are signed, and four times as fast (U-4440, sources disagree);
- ports have directions, and their latches are zero after reset;
- a write to MMU0 replaces the internal ROM.

### Unknown files

Every number planned in §3 has a file, except U-4424: the illegal-instruction details are inside
U-4425. U-4428 (port interrupt) and U-4429 (timer 1 output on P37) came from the data sheet.

### The next steps

1. MAC3: verify the firmware menu with both required images, identified by hash.
2. R-DS: find the SM8500 series instruction manual. It would settle U-4421, U-4422 and U-4423.
3. CPU7, the generated instruction tests.
