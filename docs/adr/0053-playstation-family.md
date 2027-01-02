<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0053 — PlayStation family

- Status: Accepted, 2026-12-24
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/psx/plan.md) (decisions D1 to D17), [research note](../research/psx/README.md), the specifications in `crates/top-r3000`, `crates/top-gte`, `crates/top-psx`, `crates/top-psx-gpu`, `crates/top-psx-cdc` and `crates/top-mdec`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0035](0035-atari-jaguar-family.md), [ADR-0044](0044-draw-list-enhancement-contract.md), [ADR-0045](0045-colecovision-family.md), [ADR-0048](0048-odyssey2-family.md), epic #2805

## Context

The console is one processor package (R3000A-compatible core, geometry engine
and motion decoder), a graphics chip with 1 MiB of video RAM, a sound chip with
512 KiB, a CD controller, and a board chip set with DMA, timers, interrupts and
two serial ports. Six kernel-free crates hold these parts and the sound chip is
the seventh. Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for processor, DMA and devices, because software reads timers, the
drawing status and the CD queues inside a transfer.

Most boards have two crystals: 67,737,600 Hz for processor, sound and disc, and
one near 53.69 or 53.20 MHz for the picture. They are not locked to each other
(U-4570). A timer can count dots or lines, so software sees both on one
register.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-r3000` | chip | The processor core with its cache and coprocessor 0, advanced one instruction at a time. |
| `top-gte` | chip | Geometry engine, coprocessor 2. |
| `top-psx-gpu` | chip | Command decode, primitive setup, software rasteriser, video RAM, display timing. |
| `top-psx-spu` | chip | Voices, envelopes, reverb, sound RAM transfers. |
| `top-psx-cdc` | chip | CD controller registers, queues, commands. |
| `top-mdec` | chip | Motion decoder. |
| `top-psx` | family | Kernel-free board: memory map and waits, DMA, timers, interrupts, serial ports, clocks, models, firmware identity, and the common board that joins them to the graphics, sound and motion chips. |
| `top-machine-psx` | machine | The console: processor and geometry engine, CD controller, sockets and connectors, state adapters, media, launch. It uses the public kernel API. |

`top-disc` and `top-xa-adpcm` are libraries used by the machine and the CD
controller. The `top-systems` facade re-exports the assembly as `psx` when the
machine runs.

*Amended 2027-01-01:* the arcade boards with the same chips share the wiring,
so it moved from the machine to `top-psx` (#5325).

- `top_psx::CommonBoard` holds the memories, the bytes of the program ROM, the
  processor's peripherals, the graphics, sound and motion chips, the display
  position and the order of §4. `top-psx` depends on those chips, on the bus
  interface of `top-r3000` and on `top-time`. It does not depend on the kernel,
  and no chip depends on it.
- What only one design has stands behind the trait `top_psx::Endpoint`: disc
  drive, sockets, second serial port, expansion windows, their interrupt and
  DMA requests. The board owns its endpoint and knows its type, so there is no
  dynamic call. It asks for the endpoint's next event once for each stretch of
  instructions. RAM, the scratchpad and the program ROM never reach it.
- A machine crate owns the processor with its coprocessors, its endpoint, the
  saved state, the media and the debugger. Only the console depends on
  `top-psx-cdc`. An arcade machine has its own endpoint, its own machine tag
  and its own layouts.
- Nothing that a program or a state file sees changes.

### 2. Time

Append `DomainId::Psx = 20`. The value 19 is the Game.com family (ADR-0052). Its rate depends on
the model, as the rate of `DomainId::Odyssey2` does. `PsxTimebase` carries the
profile, and a stream or a state cut binds the profile as well as the tag.

| Edge or interval, in ticks | NTSC boards | PAL boards | European PSone |
| --- | ---: | ---: | ---: |
| Ticks per second | 529,200,000,000 | 949,681,152,000 | 3,725,568,000 |
| System clock: processor, DMA, timers, serial, motion decoder | 15,625 | 28,040 | 110 |
| Timer source, system clock / 8 | 125,000 | 224,320 | 880 |
| Sound sample, 768 system clocks (44,100 Hz) | 12,000,000 | 21,534,720 | 84,480 |
| Disc sector, single speed | 7,056,000,000 | 12,662,415,360 | 49,674,240 |
| Video clock | 9,856 | 17,850 | 70 |
| Dot, 256 across (/ 10) | 98,560 | 178,500 | 700 |
| Dot, 320 across (/ 8) | 78,848 | 142,800 | 560 |
| Dot, 368 across (/ 7) | 68,992 | 124,950 | 490 |
| Dot, 512 across (/ 5) | 49,280 | 89,250 | 350 |
| Dot, 640 across (/ 4) | 39,424 | 71,400 | 280 |
| Line, 3412.5 or 3405 video clocks (U-4520) | 33,633,600 | 60,779,250 | 238,350 |
| Host sample, 48 kHz | 11,025,000 | 19,785,024 | 77,616 |
| Days of play before the last edge | 403 | 225 | 57,308 |

Every edge of the board is a whole tick, half a video clock included.

The video rate is a ratio of the system clock. That is a modelling choice,
because the hardware has none on the two-crystal boards:

- NTSC boards: 15625 / 9856, which is 15 times the colour subcarrier, or
  53,693,181.82 Hz.
- PAL boards: 2804 / 1785, or 53,203,425.88 Hz. The nominal crystal is
  53,203,425 Hz. The difference is 0.017 parts per million, far below the
  tolerance of a crystal.
- European PSone: 11 / 7, which is what that board does.

This replaces the exact nominal PAL ratio in `top-psx::clock`, 709379 / 451584.
With it a 64-bit edge would last nine days of play, and a player who only
resumes from states can pass that in one long game.

**Horizon.** The rule is the one of ADR-0037 §3.1 and ADR-0026. `u64::MAX` is the
sentinel. The exclusive live horizon is `u64::MAX` less one second of ticks, so
that the longest step fits behind it. There is no wrap and no rebase. Every
addition, alignment and deadline is checked. A step that would cross the
horizon returns a deterministic horizon error before it commits anything.

**No existing domain fits.** The grid has to be a multiple of the 33,868,800 Hz
system clock. None of the fixed or profile rates in `top-time` is. The closest,
the NTSC rate of `Tdo`, is exactly half of the NTSC rate above and puts the
system clock at 7,812.5 ticks.

### 3. Identity

1. The machine tag is `PSX1`.
2. The lock file is `schemas/psx.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags start with `PX`.
4. The behaviour epoch starts at 1.
5. Append one video source, `SourceId::PsxGpu = 25`; 24 is Game.com. Its
   samples are RGB888, because the display can read video RAM as 24-bit colour.
   Sound needs no source id, as in the Atari 7800 family.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: main RAM, scratchpad, memory control, interrupts, timers, DMA |
| `[1, 0, 0, 0]` | Processor core; the geometry engine is `[1, 1, 0, 0]` and the motion decoder `[1, 2, 0, 0]` |
| `[2, 0, 0, 0]` | Graphics chip and video RAM |
| `[3, 0, 0, 0]` | Sound chip and sound RAM |
| `[4, 0, 0, 0]` | CD controller; the drive mechanism is `[4, 1, 0, 0]` |
| `[5, 0, 0, 0]` | Controller and card port (serial port 0) |
| `[5, p, 1, n]` | Controller in connector p (1 or 2). n is 0 for a unit plugged in directly, and 1 to 4 for one in a multitap, which is itself n = 0 |
| `[5, p, 2, n]` | Memory card, numbered the same way |
| `[6, 0, 0, 0]` | Serial port 1; what is plugged in is `[6, 1, 0, 0]` |
| `[7, 0, 0, 0]` | Parallel port; what is plugged in is `[7, 1, 0, 0]` |
| `[8, 0, 0, 0]` | Audio path |

*Amended 2026-12-24:* `[4, 1, 0, 0]` (`PXDR`) holds the drive mechanism and the
position in the disc set of the disc under the lid. `PXCD` is at version 2. The
discs of a launch follow the firmware in the media list of the identity, in the
order of the set.

*Amended 2026-12-24:* two host events drive the lid. `DiscEjected` opens and
closes it, and `DiscIndex` chooses a disc of the set, counting discs only
(ADR-0066 §2.6). The session turns them into `psx_move_lid`, which stays as the
inner call. Every disc is in the media list at the start. Memory cards go in
with `psx_set_card` while the machine is built, before the first cut. Moving a
card during play waits for `Insert` (ADR-0070 step 7) and `Attach` (ADR-0065
step 9).

### 4. Order inside a step

The processor drives the board, one instruction per step.

1. The interrupt line is sampled before the instruction. If it is accepted, the
   step is the exception entry.
2. Each bus access has a position: the start of the instruction plus the clocks
   already charged to it. Every device whose state the access can observe or
   change first runs to that position. The access then takes effect, and its
   waits are charged.
3. After the instruction, devices run to its end.
4. An active DMA channel is served between instructions. The processor is
   stopped for each uninterrupted part of a transfer and devices run beside it.
   It runs again between the blocks of request mode, between list nodes, and in
   the processor window of a chopped burst.
5. When several events fall on the same tick, they are applied in this order:
   display, timers, sound, CD controller, serial ports, motion decoder, DMA
   requests, interrupt controller, processor. A cause therefore comes before
   its counter, and a request before the processor that sees it.
6. A state is cut between steps only. A transfer in parts can be open at the
   cut, and its registers are part of the state.
   *Amended 2026-12-24:* since #3897 a cut may also fall between the 512-clock
   parts of a transfer that has stopped the processor. The clocks left are
   saved in `PXBD` version 2. Nothing a program sees changes.
   *Amended 2026-12-24:* the host reads the next frame of the disc before a
   step, or a part of a stopped one, begins. If it cannot, the run ends at
   that cut with the kernel's media fault. The frame and the fault are not
   state.

*Amended 2027-01-01:* a run without a debugger lets devices fall behind over
several instructions. They catch up before the processor reaches one of them,
at the next event of any of them, and at the target of the run. The result of
items 1 to 6 is the same (note 22 of `top_psx::board`).

Item 5 is a `choice`: no source orders these units within one system clock.
Item 1 is `doc (psx-spx)`, and item 2 applies the wait model of
`top-psx::memctl`. Item 4 is what both reference emulators do. The hardware
document says that the processor can go on while it needs no bus (U-4587). A change of order raises the behaviour epoch and changes no
layout. The order of item 5 lives in one place in the machine.

### 5. Picture

The picture that software can read back is the one in the emulated video RAM.
`top-psx-gpu` draws it in software, and that is the Exact model. Command decode
and primitive setup are separate from the pixel loops, so that a later path on
the host's graphics hardware can reuse them. That path needs new record kinds
and a new version of the ADR-0044 list. It is not decided here.

### 6. What the first machine (M1) composes

- the models of `top-psx::ConsoleProfile`, both video standards
- processor, geometry engine, main RAM, DMA, timers, interrupts
- graphics chip, sound chip and motion decoder
- the CD controller with an open lid or no disc
- a digital pad in either connector, and no memory card
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the 512 KiB firmware, identified by hash. A launch without it
is refused. Until an image is available, M1 is checked with programs written for
this project and placed in the firmware socket by the test.

### 7. Out of scope

Each of these is a later ticket of the plan:

- reading a disc, disc audio, disc sets, and subchannel side files
- memory cards, analog pads, the other controllers, and the multitap
- the link between two consoles, and parallel port devices
- a Play profile
- a high-level replacement for firmware calls, and a firmware image shipped by
  the project; the second is an open question for the owner

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- Played time has a limit. A state and all the states saved after it share one
  clock, and that clock ends after 403 days of play on NTSC boards and 225 days
  on PAL boards. The machine then stops with the horizon error. A new start from
  power on begins again at zero.
- The PAL ratio in `top-psx::clock` changes before the first state is saved.
- Savestate identity: a new tag, a new lock file and new chunk tags. No
  existing family's identity changes.
- Determinism: none. Drawing in software keeps the picture independent of the
  host.
- Speed: the cost of the machine is **UNVERIFIED**. Item 2 of §4 allows lazy
  devices, so a step that touches only RAM does not advance them.

## Alternatives considered

- **The system clock as the tick, with a saved remainder for the picture.** This
  was plan decision D4. It is cheap and correct at every point the processor
  can observe, but no dot or line edge is a tick. The display and two timer
  sources would each need their own rounding rule.
- **The exact nominal PAL crystal.** Nine days of play before the last edge.
- **One rate for all models.** A common multiple of the three is far too fine
  for a 64-bit edge.
- **Two domains, one for each crystal.** The timers join both in one register,
  so every read would convert between them.
- **Processor running from its cache during DMA.** The document describes it, but
  not in enough detail to give an instruction a position: it leaves open what a
  cache miss does and when the write queue drains (U-4587).

## Acceptance tests

- The clock constants give the whole numbers of the table in §2.
- A synthetic program counts lines with timer 1 and system clocks with timer 2
  for one field, and both agree with the table on NTSC and PAL.
- A synthetic program reads a timer before and after a transfer, and the
  difference is the documented length of that transfer.
- A vertical blank that falls inside an instruction is seen before the next
  instruction.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut in a branch delay slot, between a load and its use, between two blocks of
  a transfer, and inside a polyline.
- A machine started a few steps before the horizon runs to the last step that
  fits, then returns the horizon error with its state unchanged.
- The rows of `schemas/psx.lock` match the layouts in the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3 to 6 has been built or run.
- No firmware has run on this board.
- Hardware questions: [U-4501](../unknowns/U-4501-psx-bus-wait-cycles.md), [U-4520](../unknowns/U-4520-psx-gpu-line-length.md), [U-4521](../unknowns/U-4521-psx-gpu-drawing-time.md), [U-4570](../unknowns/U-4570-psx-oscillator-phase.md), [U-4580](../unknowns/U-4580-psx-dma-word-timing.md) and [U-4587](../unknowns/U-4587-psx-cpu-during-dma.md).
