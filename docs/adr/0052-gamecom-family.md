<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0052 — Game.com family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/gamecom/plan.md), [research note](../research/gamecom/README.md), the specifications in `crates/top-sm85/src/lib.rs`, `crates/top-sm8521/src/lib.rs` and `crates/top-gamecom/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0019](0019-neo-geo-pocket-family.md), [ADR-0045](0045-colecovision-family.md), epic #2907

## Context

The Tiger Game.com and the Game.com Pocket Pro are one board: a Sharp SM8521
microcomputer with its processor core and peripherals, a 256 KiB system ROM,
video RAM, 8 KiB of extended RAM, one or two cartridge slots, keys, a touch
panel and a 200 x 160 LCD. Three crates hold these parts and are in the
workspace. `top-gamecom::board::Board` runs synthetic programs through the whole
memory map. No kernel composition, output or saved state exists.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, lock rows and instance paths. It also needs a rule
for time inside an instruction, because titles play samples by writing the DAC
register from a timed loop, so a write at the wrong time is audible.

Two oscillators clock the board. The main one is 11,059,200 Hz in the clock
diagram of Sharp's SM8521 data sheet (p. 18) and in the reference emulator; the
crystal on the board has not been read (U-4420). The other is 32,768 Hz and drives the clock
timer and, when selected, the processor.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-sm85` | chip | The processor core, advanced one instruction at a time. |
| `top-sm8521` | chip | The register file and what is behind it: clocks, interrupts, timers, MMU, LCD registers, DMA, sound, and later the UART and ports. |
| `top-gamecom` | family | Kernel-free board: memory map, slots and cartridges, keys and touch on the port lines, models, firmware identity, and the step that joins the two chips. |
| `top-machine-gamecom` | machine | The assembly: scheduling, picture and sound output, state adapters, launch. It uses the public kernel API. |

The `top-systems` facade re-exports the assembly as `gamecom` when the machine
runs.

### 2. Time

Append `DomainId::Gamecom = 19`. One tick is half a
main-oscillator period: **22,118,400 ticks per second**, the least common grid of
the two oscillators.

| Edge or interval | Ticks |
| --- | ---: |
| Main-oscillator period | 2 |
| System clock, main / 2, 4, 8, 16, 32 | 4, 8, 16, 32, 64 |
| Sub-oscillator period | 675 |
| System clock, sub / 2 | 1,350 |
| Timer count, main / 2 or main / (512 x 2^n), n = 1..7 | 4 or 1,024 x 2^n |
| Clock timer, one second | 22,118,400 |
| Wave channel sample, time constant P (U-4440) | 2 x (P - 1) |
| Warm-up after reset, 2^18 main periods | 524,288 |
| LCD line at the values software is known to write (U-4430) | 1,280 |
| Picture, 200 lines and 7 blank lines of that length | 264,960 |

No existing domain fits. A grid that holds both oscillators must be a multiple
of 22,118,400 = 2^15 x 3^3 x 5^2 ticks per second. The rate of every domain in
`top-time`, and both rates proposed in ADR-0048, was divided by the two
frequencies. None holds the main oscillator. `Ngp`, `NgMvs`, `Gb`, `Gba` and one
`SnesApu` rate hold only the sub oscillator.

Both models use the same rate. If U-4420 is settled with another crystal, a tick
stays half a main period, the rate changes with it, and the behaviour epoch goes
up. The sub oscillator may then stop being a whole number of ticks.
`RegisterFile` already saves its remainder, so no layout changes.

The 48 kHz host output is not on the grid. It is resampled after the machine,
from time-stamped changes.

### 3. Identity

1. The machine tag is `GCOM`.
2. The lock file is `schemas/gamecom.lock`. The first saved layout creates it,
   and its rows are append-only.
3. Chunk tags start with `GC`. The core is the exception: it has the standalone
   chunk `SM85`, and its row goes in `schemas/shared.lock`, as for the SM83 and
   the TLCS-900/H.
4. The behaviour epoch starts at 1.
5. Append one video source, `SourceId::GamecomLcd = 24`.
   A sample is the grey level, 0 (lightest) to 4 (darkest). Sound needs no
   source id, as in the Atari 7800 and PC-FX families.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: internal, video and extended RAM, and the model |
| `[1, 0, 0, 0]` | SM85CPU core |
| `[2, 0, 0, 0]` | SM8521 register file and peripherals |
| `[3, 0, 0, 0]` | Cartridge slots; the slots are `[3, 1, 0, 0]` and `[3, 2, 0, 0]` |
| `[4, 0, 0, 0]` | Keys and touch panel |
| `[5, 0, 0, 0]` | Serial connector |
| `[6, 0, 0, 0]` | Picture and audio path |

### 4. Order inside a step

The processor drives the board, one instruction per step.

1. The board accepts a pending interrupt, then the core runs one instruction.
   Its accesses take effect in program order.
2. The peripherals then advance by the length of the instruction. A timer
   request is seen before the next instruction.
3. A change of the DAC or of a sound register is heard at the end of the
   instruction that made it.
4. In HALT the board advances to the next request or to the end of the run, not
   one cycle at a time. A block copy runs there and takes no time (U-4433).
5. A state is cut between steps only.

No source gives the cycle of each access inside an instruction, or a measured
instruction length (U-4421). Finer steps would only add invented detail. If such
a source appears, the core can report access times. That changes the behaviour
epoch.

### 5. What the first machine (M1) composes

- both models, with one or two plain ROM cartridges
- the core, the register file, timers, interrupts, MMU, DMA, the two wave
  channels and the DAC
- the picture, one LCD line for each picture column, and one LCD interrupt per
  picture
- keys and touch position, from the machine's own input structure
- one Exact profile
- power on, reset, run, stop, save and restore

The rate of the picture follows from the timing registers by the formula of the
data sheet (pp. 37, 38). It is 83.5 Hz at the values software is known to write,
and has not been measured (U-4430).

The user supplies two images, identified by hash: the 4 KiB ROM inside the
microcomputer and the 256 KiB system ROM. A launch without either is refused.
Until images are available, M1 is checked with programs written for this
project.

### 6. Out of scope

- the noise channel, which no source describes (U-4441); its registers are kept
- the serial port, the link between two consoles, and the two serial kits
- keeping the extended RAM between sessions, which needs console memory that is
  not tied to a cartridge; in M1 it lives in the state file only
- the mapping from the host pointer to the touch panel, which waits for the
  shared pointer contract
- a high-level replacement for firmware calls
- a Play profile, unless the speed census asks for one

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- `RegisterFile::advance` counts and returns main-oscillator periods, the chip's
  own clock, and the machine converts them to ticks by doubling. The chip saves
  the remainder of the sub oscillator in half periods, which are ticks, so the
  sub-oscillator case is exact. No layout depends on the machine's tick.
- Savestate identity: a new tag, a new lock file, new chunk tags and one shared
  row. No existing family's identity changes.
- Determinism: none. The clock timer counts the emulated sub oscillator and
  never reads the host clock.
- Speed: the cost of the machine is **UNVERIFIED**.

## Alternatives considered

- **A tick of one whole main period.** The sub oscillator would be 337.5 ticks,
  so its edges could not be scheduled without a fraction.
- **An existing grid plus a saved remainder for the main oscillator.** Every
  processor cycle would then need rounding, to save one enum value.
- **Two domains, one for each oscillator.** The processor can run from either,
  so both would meet in one scheduler anyway.
- **One crate for the whole microcomputer.** The core is common to a Sharp
  series and is tested alone; the peripherals belong to this part.

## Acceptance tests

- The clock constants give the whole numbers of the table in §2.
- A state or a stream with any earlier domain or source tag decodes the same
  after the two appends. The tag tests in
  `top-state`, `top-bus` and `top-host-api` pin every earlier value.
- A synthetic program that changes the system clock during a run keeps the clock
  timer exact.
- A program that writes the DAC from a timer interrupt gives output changes at
  the ticks where its writes ended.
- A program in HALT receives one LCD interrupt per picture.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut in HALT, inside a pass of a wave channel, and between two sub-oscillator
  edges.
- The rows of `schemas/gamecom.lock` match the layouts in the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3–5 has been built or run.
- No firmware has run on this board.
- Hardware questions: [U-4420](../unknowns/U-4420-gamecom-main-crystal.md), [U-4421](../unknowns/U-4421-gamecom-sm85-cycle-counts.md), [U-4427](../unknowns/U-4427-gamecom-sm85-standby-wake.md), [U-4430](../unknowns/U-4430-gamecom-lcd-timing.md), [U-4433](../unknowns/U-4433-gamecom-dma-timing.md), [U-4440](../unknowns/U-4440-gamecom-wave-channel-frequency.md), [U-4441](../unknowns/U-4441-gamecom-noise-generator.md) and [U-4451](../unknowns/U-4451-gamecom-battery-ram.md).
