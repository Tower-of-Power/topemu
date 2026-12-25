<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0054 — CD-i family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/cdi/plan.md) (decisions D1 to D18), [research note](../research/cdi/README.md), [processor profile design](../research/cdi/m68000-68070-profile.md) (accepted), the specifications in `crates/top-scc68070`, `crates/top-mcd212`, `crates/top-cdic`, `crates/top-m48t08`, `crates/top-xa-adpcm` and `crates/top-cdi`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0028](0028-snes-family.md), [ADR-0045](0045-colecovision-family.md), [ADR-0048](0048-odyssey2-family.md), epic #2801

## Context

A Philips CD-i player of the Mono-I generation has an SCC68070 (a 68000 with
timers, serial ports, DMA and an MMU on the chip), an MCD212 video chip with
1 MiB of DRAM, a CDIC disc interface, a SLAVE microcontroller for input, a
battery RAM with a clock, a 512 KiB system ROM and a cartridge connector. Six
crates hold these parts. Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for processor, DMA and devices. The video chip runs a program of its own
that reads DRAM and reloads registers on every line, and the processor edits
that program while it runs. Without an order, the same program could show a
line with either the old or the new colours.

The board has several crystals. Video and processor share one; the disc
interface has its own. They are not locked to each other.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-m68000`, profile `Scc68070` | chip | The processor: instructions, frames, clocks. |
| `top-scc68070` | chip | What surrounds the processor on the same chip: timers, UART, I²C, DMA, MMU, interrupt controller. |
| `top-mcd212` | chip | Control programs, plane decoders, mixer, cursor, raster, DRAM slots. |
| `top-cdic` | chip | Sector buffers, sector filter, commands, ADPCM playback. |
| `top-m48t08` | chip | Battery RAM and calendar. |
| `top-cdi` | family | Kernel-free board: decode, DRAM and ROM, interrupt wiring, SLAVE messages, pointing devices, disc label, firmware identity, clocks. |
| `top-machine-cdi` | machine | The assembly: wiring, scheduling, state adapters, media, launch. It uses the public kernel API. |

`top-xa-adpcm` and `top-disc` are libraries. `top-systems` re-exports the
assembly as `cdi` when the machine runs.

The processor follows the accepted design: `Cpu<Scc68070>`, chunk `SC70` in
`schemas/shared.lock`. Three differences stay in the family's bus code: a bus
cycle repeated by `BERR` with `HALT` (P5), one more clock per external cycle
while the MMU is on (P9), and the vectors of on-chip interrupts (P12).

#### The processor: `Cpu<Scc68070>` with `top-scc68070`

The family composes two units for the one chip. `top_m68000::Cpu<Scc68070>` is
the bus master: it runs instructions and asks for bus cycles. The devices in
`top-scc68070` answer the on-chip addresses, translate through the MMU, raise
interrupt levels and own the DMA channels. Neither crate names the other; the
board in `top-cdi` joins them, and `top-machine-cdi` schedules them. The saved
state of the processor is `Scc68070Scalars`, chunk `SC70`, at path
`[1, 0, 0, 0]`. The design is in `docs/research/cdi/m68000-68070-profile.md`.
The header of the profile lists what the 68070 does otherwise.

### 2. Time

Append `DomainId::Cdi = 21`. The grid has one rate for both television
standards: **423,360,000,000 ticks per second**
(`CdiTimebase::TICKS_PER_SECOND`).

| Edge or interval, in ticks | 50 Hz | 60 Hz |
| --- | ---: | ---: |
| Video crystal, 30 MHz or 4,320,000,000 / 143 Hz | 14,112 | 14,014 |
| Processor clock (/ 2) | 28,224 | 28,028 |
| UART and I²C clock (/ 4) | 56,448 | 56,056 |
| Timer tick (/ 192) | 2,709,504 | 2,690,688 |
| Double-resolution pixel (/ 2) | 28,224 | 28,028 |
| Line, 1,920 crystal periods | 27,095,040 | 26,906,880 |
| Field, 312 or 262 lines | 8,453,652,480 | 7,049,602,560 |
| Field with interlace, 312.5 or 262.5 lines | 8,467,200,000 | 7,063,056,000 |

| Edge or interval, both standards | Ticks |
| --- | ---: |
| CDIC clock, 22,579,200 Hz | 18,750 |
| Second CDIC clock, 19,353,600 Hz | 21,875 |
| Disc sector, 75 Hz | 5,644,800,000 |
| CD audio sample, 44,100 Hz | 9,600,000 |
| ADPCM sample, 37,800 Hz | 11,200,000 |
| ADPCM sample, 18,900 Hz | 22,400,000 |
| Microcontroller clock, 4 MHz | 105,840 |
| Host sample, 48 kHz | 8,820,000 |

Rules:

1. **Two crystals, one grid.** The video crystal and the disc crystal are
   independent. Each is placed on the common grid at its exact nominal rate;
   neither is rounded to the other.
2. **Horizon.** A 64-bit edge lasts 504 days of play. The timebase checks every
   deadline against it and refuses one past the end.
3. **Calendar.** The battery RAM has a crystal of its own. Software sees only
   whole seconds, so the machine calls the chip every 423,360,000,000 ticks. The
   first date comes from the session, never from the host clock. A clock
   without saved data starts at that date and runs (ADR-0069 S4); one with
   saved data goes on from it.
4. **UART.** The board may feed the UART from 4.9152 MHz (U-4606). That period
   is 86,132.8125 ticks. Its edges are placed on the grid with a saved
   rational remainder, as for The Voice in ADR-0048.
5. **Crystal values.** The 60 Hz value is inferred from the colour television
   line rate; the datasheet prints 30.2097 MHz and a measurement gives
   30.2098 MHz (U-4670). A corrected value needs a new behaviour epoch. A
   corrected crystal that does not divide this grid is a new `DomainId`, not a
   change of this one.

**No existing domain fits.** The smallest rate that has both video crystals and
44,100 Hz as whole divisors is 211,680,000,000. The rates in `top-time` are
smaller, or are not a multiple of it: `Tdo`, `NgAes` and `Jag`. The
PlayStation rates of ADR-0053 are not either. Doubling the smallest rate makes
the second CDIC clock whole.

### 3. Identity

1. The machine tag is `CDI1`.
2. The lock file is `schemas/cdi.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags of the board start with `CI`. The three chips that only this
   family uses keep the tags in their crates, `M212`, `CDIC` and `M48T`, in the
   same lock file. No lock file on main has any of these. `CD00` (Mega CD)
   exists, and `CDIC` does not collide with it. `SC70` is in `shared.lock`.
4. The behaviour epoch starts at 1.
5. Append one video source, `SourceId::CdiMcd212`, in
   `crates/top-bus/src/av.rs`, with the next free number at rebase. Its samples
   are RGB888, 768 to a line, after mixing. Sound needs no source id.
6. Instance paths use the numbered form of ADR-0045:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: both DRAM banks, reset steering, interrupt wiring |
| `[1, 0, 0, 0]` | Processor; the devices on its chip are `[1, 1, 0, 0]` |
| `[2, 0, 0, 0]` | MCD212 |
| `[3, 0, 0, 0]` | CDIC; the drive mechanism is `[3, 1, 0, 0]` |
| `[4, 0, 0, 0]` | SLAVE; the pointing device in port p (1 or 2) is `[4, p, 0, 0]` |
| `[5, 0, 0, 0]` | Battery RAM and calendar |
| `[6, 0, 0, 0]` | Cartridge connector; the Digital Video Cartridge is `[6, 1, 0, 0]` and its chips `[6, 1, n, 0]` |
| `[7, 0, 0, 0]` | Audio path |

### 4. Order inside one tick

The processor and the DMA channels drive the board, one bus cycle per step.

1. Before a bus cycle takes effect, every device whose state it can observe or
   change runs to the tick of that effect.
2. An active DMA channel is served between two bus cycles of the processor.
   Channel 1 comes before channel 2, and both before the processor.
3. An access to DRAM waits for its slot, which the MCD212 decides. An access to
   ROM waits for the acknowledge delay that the MCD212 is programmed for.
4. When several events fall on one tick, they are applied in this order: MCD212,
   on-chip timers and serial devices, CDIC and drive, SLAVE, cartridge, calendar,
   DMA requests, interrupt controller, DMA cycle, processor cycle.
   A cause therefore comes before the request it raises, and a request before
   the processor that samples it. This order is *tie revision 1* in the machine
   identity; a change is a new revision with a new behaviour epoch, never an
   edit of this list. The two bus cycles in it are those that start on the tick.
   The effect of a cycle that ends on the tick is a cause, and comes before the
   DMA requests and the interrupt controller.
5. A state is cut between steps. An instruction or a DMA operation may be open
   at the cut; its registers are part of the state.

Item 2 is `official` (SCC68070 specification, §8.3) for the priorities. Item 3
is `official` (MCD212 datasheet, §3 and §4.2) for the slots. Whether an
access that arrives inside a system slot still uses it is U-4626. Item 4 is a `choice`: no source
orders these units within a tick. Where a bus cycle falls inside an instruction
follows the profile design (U-4601). A change of order raises the behaviour
epoch and changes no layout.

### 5. Bus errors, and what needs P4

The profile delivers the exception with its 17-word frame. Its last part, P4, is
deferred: `RTE` from that frame with the rerun bit asking for the faulted cycle
to run again.

Two units of this board can refuse a cycle:

| Unit | When | What software does next | Needs P4 |
| --- | --- | --- | --- |
| MCD212 bus-error timer | an access that nobody answers, for one line, if software set the enable bit | test whether hardware is present: the handler notes the error and leaves by another path, or returns with the rerun bit off | no |
| On-chip MMU | no matching segment, a segment too short, or no permission, once software turned translation on | repair the segment table and return, so that the access runs again | **yes, only here** |

So P4 matters to software that turns the MMU on **and** resumes after a fault,
such as a stack that grows on demand. Evidence that players do not do so:

- The CD-i specification, chapters I to VIII, does not mention an MMU or a bus
  error; a text search on 2026-12-24 found neither. `official`, by absence.
  Its appendices were not all searched.
- The MCD212 datasheet and the SCC68070 specification describe the mechanisms
  and name no CD-i use.
- MAME builds the long frame, but its `RTE` for this processor accepts formats 0
  and 8 and raises a format error for `F`. Software that runs there never
  returns through a long frame. `emulator, read`.
- CeDImu's `RTE` drops a long frame and continues at the stacked program
  counter, without a rerun. `emulator, read`.

The middle column of the first row is `inferred`; no CD-i program was
disassembled for it.

**When to lift the deferral:** at the first of these:

1. `RTE` from format `F` with the rerun bit asking for a rerun. The profile raises
   vector 14, which `Bus::stack_boundary` reports, and leaves the frame on the
   stack;
2. a write that turns the MMU on, followed by a bus error raised by the MMU.

The machine reports both events to its host in every build, as a `Report` of
`top-machine-cdi`: the first with the tick, the address of the `RTE` and the
special status word, the second with the tick and the address of every access that
the MMU refused. They change nothing in the run. A return with the rerun bit off
is not reported, since it needs nothing. When either event comes from real
firmware, the report goes to the architecture guardian, who lifts the deferral.
The host session does not show the reports yet.

An MMU that is turned on and never faults does not need P4.

### 6. What the first machine (M1) composes

- the Mono-I board at 50 Hz or 60 Hz, with 1 MiB of DRAM
- the processor with its on-chip devices, and the MCD212
- the CDIC with no disc or an open tray
- the SLAVE as messages, with one pointing device in either port
- the battery RAM and calendar
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the 512 KiB system ROM, identified by hash. A launch without
it is refused. Until an image is available, M1 is checked with programs written
for this project and placed in the ROM socket by the test.

### 7. Out of scope

Each of these is a later ticket of the plan:

- reading a disc, disc audio, and the identification of CD-i Ready and bridge
  discs in the import path
- the Digital Video Cartridge
- the SLAVE's own program, and the boards after Mono-I
- the link between two players over the serial port
- a Play profile
- a replacement for CD-RTOS

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- One rate for both standards: an edge converts to seconds without knowing the
  model. A state or a stream still binds the model.
- Savestate identity: a new tag, a new lock file and new chunk tags. No existing
  family's identity changes.
- Determinism: the calendar needs a starting date from the session. There is no
  other source outside the grid.
- Speed: the cost of the machine is **UNVERIFIED**. Item 1 of §4 allows lazy
  devices, so a cycle that touches only ROM does not advance the disc side.

## Alternatives considered

- **Two domains, video and disc, compared as exact rationals (ADR-0028 §1).** It
  would never run out, but every event would need a comparison across domains.
  The common grid is exact as well, and lasts 504 days.
- **A rate per standard.** 50 Hz players alone could use a coarser grid and gain
  years of horizon that nobody needs, at the cost of a second set of constants.
- **The smallest common rate, 211,680,000,000.** It lasts twice as long, but
  the second CDIC clock would fall on half ticks, and its waits are not known
  yet (U-4642).
- **One processor instruction per step.** Plan decision D7 allowed it. The
  profile runs by bus cycle, so the board can place each access in its DRAM
  slot.
- **One chunk for the whole SCC68070.** The processor comes from a shared crate,
  and one chip crate may not depend on another.

## Acceptance tests

- A state or a stream with any earlier domain tag decodes as before, and the new
  tag decodes to the new domain.
- Every row of the tables in §2 is checked against the clock constants of
  `top-cdi`, `top-mcd212` and `top-scc68070`.
- A deadline past the horizon is refused, and the last one before it is not.
- A second of play gives 75 sectors, 44,100 audio samples and one calendar
  second, at both standards.
- A synthetic program that changes a colour in a control program, one cycle
  before and one cycle after the fetch, shows the change on this line and on the
  next.
- A timer event and a processor interrupt sample on the same tick: the sample
  sees the request.
- An access that nobody answers raises the exception with the timer enabled, and
  the handler can leave without a rerun. A request for a rerun is logged.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut inside an instruction, inside a DMA operation, and between two fields of
  an interlaced picture.
- The rows of `schemas/cdi.lock` match the layouts in the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3–6 has been built or run.
- No system ROM has been run on this board, so the evidence in §5 comes from
  documents and other emulators, not from firmware.
- The CDIC clocks and the 4 MHz microcontroller clock are from one emulator.
- Hardware questions: [U-4601](../unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md), [U-4605](../unknowns/U-4605-cdi-interrupt-wiring.md), [U-4606](../unknowns/U-4606-cdi-scc68070-uart-external-clock.md), [U-4626](../unknowns/U-4626-cdi-mcd212-slot-arbitration.md), [U-4642](../unknowns/U-4642-cdi-cdic-dma-and-stall.md), [U-4670](../unknowns/U-4670-cdi-crystal-per-board.md) and [U-4672](../unknowns/U-4672-cdi-system-rom-size.md).

## References

- Philips Semiconductors, *SCC68070 Product specification*, April 1993, §5.6,
  §5.10, §7, §8.3.
- Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995,
  §3, §4.2, §5.2.
- *CD-i Full Functional Specification*, chapters I to VIII.
  <https://icdia.co.uk/docs/>
- MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`:
  `src/mame/philips/cdi.cpp:70-72`, `266-290`, `471-474`, `518-519`;
  `src/devices/cpu/m68000/m68k_in.lst:7230-7282`;
  `src/devices/cpu/m68000/m68kcpu.h:1411`, `1792-1795`. Behaviour read; no code
  taken.
- CeDImu at commit `8e49f99d1473341ff76c6afee2f11c935ed17ceb`:
  `src/CDI/cores/SCC68070/InstructionSet.cpp:2365-2393`. Behaviour read; no code
  taken.
