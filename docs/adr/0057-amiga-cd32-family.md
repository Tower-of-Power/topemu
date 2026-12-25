<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0057 — Amiga CD32 family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/cd32/plan.md) (decisions D1 to D15), [research note](../research/cd32/README.md), the specifications in `crates/top-m68020`, `crates/top-aga`, `crates/top-paula`, `crates/top-cia8520`, `crates/top-akiko` and `crates/top-cd32`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0032](0032-multi-master-dma-arbitration.md), [ADR-0045](0045-colecovision-family.md), [ADR-0053](0053-playstation-family.md), [ADR-0054](0054-cdi-family.md), [ADR-0056](0056-saturn-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #2967

## Context

The console has a 68EC020 processor, the AGA chipset (Alice for the beam, DMA,
Copper and Blitter; Lisa for the picture; Paula for sound, interrupts and pots),
two 8520 interface adapters, the Akiko gate array with a double-speed CD drive,
2 MiB of Chip RAM and two 512 KiB ROMs. Six kernel-free crates hold these parts.
Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order inside a colour clock. Alice gives each access to Chip RAM one colour
clock, and the processor gets only what the display, the sound, the Copper and
the Blitter leave. Without a fixed order, a Copper write and a processor write
that are ready together could reach a register either way round, and a colour
would change one dot group early or late. A processor that runs whole
instructions cannot wait for such a slot in the middle of one.

Everything except the disc side comes from one crystal, 28,375,160 Hz on PAL
boards and 315,000,000 / 11 Hz on NTSC boards. Plan decision D4 made that crystal
period the tick, which leaves no whole tick for a CD audio sample.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-m68020` | chip | The 68EC020: instructions, exceptions, cache, bus cycles, timing, its saved continuation. |
| `top-aga` | chip | Alice (beam, slot owner, DMA pointers, Copper, Blitter) and Lisa (shifters, sprites, priority, colours, collision), over one register map. |
| `top-paula` | chip | Sound channels, interrupt controller, UART, pots, disk registers. |
| `top-cia8520` | chip | Ports, timers, event counter, serial register, interrupt control. |
| `top-akiko` | chip | Identification, chunky-to-planar converter, I²C lines, CD host interface. |
| `top-cd32` | family | Kernel-free board: memory map, overlay, interrupt wiring, ports and controllers, EEPROM, drive model, console profiles, firmware identity. |
| `top-machine-cd32` | machine | The assembly: slot loop, state adapters, media, launch. It uses the public kernel API. |

`top-disc` is a library used by the machine and the drive model. The
`top-systems` facade re-exports the assembly as `cd32` when the machine runs.

### 2. Time

Append `DomainId::Cd32 = 24`. The value 23 is the Dreamcast family (ADR-0060).
The grid has one rate for both video standards: **401,310,000,000 ticks per
second** (`Cd32Timebase::TICKS_PER_SECOND`).

| Edge or interval, in ticks | PAL | NTSC |
| --- | ---: | ---: |
| Crystal period, one super-high-resolution pixel | 14,143 | 14,014 |
| Processor clock, one high-resolution pixel (/ 2) | 28,286 | 28,028 |
| Low-resolution pixel (/ 4) | 56,572 | 56,056 |
| Colour clock, one DMA slot, one unit of a Paula period (/ 8) | 113,144 | 112,112 |
| CIA E clock (/ 40) | 565,720 | 560,560 |
| Line of 227 colour clocks | 25,683,688 | 25,449,424 |
| Line of 228 colour clocks | — | 25,561,536 |
| Field of 312 or 262 lines | 8,013,310,656 | 6,682,435,760 |
| Field of 313 or 263 lines | 8,038,994,344 | see below |

| Edge or interval, both standards | Ticks |
| --- | ---: |
| CD audio sample, 44,100 Hz | 9,100,000 |
| Disc sector, single speed, 75 Hz | 5,350,800,000 |
| Disc sector, double speed, 150 Hz | 2,675,400,000 |
| Host sample, 48 kHz | 8,360,625 |

NTSC lines alternate between 227 and 228 colour clocks. The field of 262 lines in
the table has 131 of each. A field of 263 lines is one line longer, of either
length, depending on which length it starts with. Both standards let software
program other totals, and those are whole colour clocks too.

Rules:

1. **One domain, one rate.** An edge converts to seconds without knowing the
   standard. A stream and a state cut still bind the standard, because the length
   of a colour clock depends on it. The standard is fixed for a powered board:
   `BEAMCON0` changes line and field totals, never the crystal.
2. **One adjusted value.** The rule of ADR-0056 §2 allows 2 parts per million:

   | Clock | Nominal | On this grid | Difference |
   | --- | ---: | ---: | ---: |
   | PAL crystal | 28,375,160 Hz | 28,375,167.93 Hz | +0.28 parts per million |
   | NTSC crystal | 315,000,000 / 11 Hz | the same | none |
   | CD audio and sectors | 44,100, 75 and 150 Hz | the same | none |

   This is timebase revision 1. A changed ratio is a new revision and a new
   behaviour epoch.
3. **Horizon.** A 64-bit edge lasts 532 days of play. The rule is the one of
   ADR-0053 §2: `u64::MAX` is the sentinel, the exclusive live horizon is one
   second before it, nothing wraps or rebases, and a step that would cross it
   returns a deterministic error before it commits anything.
4. **The disc clock is a choice.** Whether the drive has its own crystal is not
   known (U-4905). The grid takes 44,100 Hz as exact. If the board turns out to
   divide the master crystal, that is a new timebase revision.

**Why not an existing domain.** One rate in `top-time` would do: the PAL rate of
`Saturn`, 1,281,934,080,000, holds both crystals within 1.1 parts per million and
44,100 Hz exactly. It is not used, for three reasons:

- `DomainId::Saturn` has two rates, selected by the Saturn's own video standard. A
  tag that sometimes means a CD32 would need a third profile.
- That grid can still change with a Saturn question (U-4800). A new Saturn
  revision would then change the CD32's identity.
- It lasts 166 days instead of 532, and moves the NTSC crystal as well.

### 3. Identity

1. The machine tag is `CD32`.
2. The lock file is `schemas/cd32.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags of the board start with `C3`. Akiko is `C3AK` and is in the same
   file, because only this console has it.
4. The chips that a later Amiga-family console would use again go to
   `schemas/shared.lock`:

   | Tag | Unit |
   | --- | --- |
   | `M020` | 68EC020, with its cache and continuation |
   | `ALIC` | Alice |
   | `LISA` | Lisa |
   | `PAUL` | Paula |
   | `C852` | 8520 interface adapter |

   Alice and Lisa carry the chipset revision of plan decision D12 in their
   layouts. An older revision is then a value, not a new tag. No lock file on
   main has any of these tags.
5. The behaviour epoch starts at 1. The identity also carries timebase revision 1
   (§2), tie revision 1 (§4) and the video standard.
6. Append one video source, `SourceId::AgaLisa`, with the next free value at
   merge. Its samples are RGB888. Sound needs no source id, as in the PlayStation
   family.
7. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: Chip RAM, overlay, interrupt lines |
| `[1, 0, 0, 0]` | Processor |
| `[2, 0, 0, 0]` | Alice |
| `[3, 0, 0, 0]` | Lisa |
| `[4, 0, 0, 0]` | Paula |
| `[5, n, 0, 0]` | Interface adapter A (n = 1) or B (n = 2) |
| `[6, 0, 0, 0]` | Akiko; the drive mechanism is `[6, 1, 0, 0]` and the save EEPROM `[6, 2, 0, 0]` |
| `[7, p, 0, 0]` | Unit in controller connector p (1 or 2); the keyboard connector is p = 3 |
| `[8, 0, 0, 0]` | Expansion connector; what is plugged in is `[8, 1, 0, 0]` and its chips `[8, 1, n, 0]` |
| `[9, 0, 0, 0]` | Audio path |

### 4. Order inside a step

A step is one colour clock. It starts at tick t and ends at t + C, where C is
the colour clock of §2.

1. **Beam.** Alice moves the beam. A new line or field raises its events and
   resets what they reset.
2. **Timed devices.** Every device event due at or before t is applied, in this
   order: interface adapters, drive, Akiko, controllers, expansion connector. An
   event due inside a step is therefore seen by the next one. The E clock is
   five colour clocks and starts with the first step after power-on, so every
   adapter edge falls on a step boundary. A sound sample from the disc keeps its
   own tick in the audio path. Any other event that is not on a step boundary (a
   sector delivery, a drive or Akiko event, a controller change) is applied up to
   one colour clock late. That is a stated limit of tie revision 1.
3. **Slot owner.** Alice names one owner for this colour clock, from the whole
   machine state as it is after items 1 and 2. Owners in order: the fixed slots
   (refresh, disk, sound, sprites) and the display fetch, then the Copper, then
   the Blitter, then Akiko, then the processor. `BLTPRI` and the rule that lets
   a waiting processor in between Blitter cycles belong to Alice. Akiko and the
   processor compete only with a request made before t. Akiko uses the kind of
   slot that the processor uses, so the same rules of Alice apply to it.
4. **Transfer.** The owner's one access takes effect: memory is read or written,
   or a chip register is written. There is one transfer in a step, so two writes
   can never tie.
5. **Chips.** Copper and Blitter do their internal work, then Paula, then Lisa,
   which produces the picture of this colour clock. How many clocks later a
   register write shows is a delay inside Lisa (U-4902), not a matter of order.
6. **Interrupts.** Requests raised in items 1 to 5 reach Paula, and Paula sets
   the interrupt level.
7. **Processor.** It runs up to t + C and stops there, wherever it is. It has
   four of its own clocks in a step. A cycle that needs no slot takes effect at
   its own clock inside the step. A cycle that needs one makes its request and
   waits for item 3 of a later step. The new interrupt level is visible to it,
   and it accepts an interrupt only at an instruction boundary.

One function, `slot::step` in `top-machine-cd32`, contains this list and is the
only place that calls the chips. The order is *tie revision 1* in the machine
identity. A change of order is a new revision and a new behaviour epoch, never
an edit, and it changes no layout.

Which class of access has priority over which in item 3 is `official` for the
original chipset (Hardware Reference Manual, chapter 6). The place of a wide
fetch among the slots is U-4901. The place of Akiko is a `choice` (U-4963). The
order of the seven items is also a `choice`: no document orders the units within
a colour clock. Which processor cycles need a slot besides Chip RAM and the
custom registers, and how many clocks a granted cycle still takes, is U-4908.

### 5. The processor's saved continuation

The processor can be stopped at any of its clocks. `top-m68020` therefore holds
its position as plain data of a fixed size, in two parts, because the processor
overlaps instructions with bus cycles:

| Part | Holds |
| --- | --- |
| Sequencer | the instruction words taken so far, the place inside the instruction, the operands and addresses already computed, the clocks left in the current internal operation |
| Bus unit | the prefetch pipe, and at most one open transfer: address, size, direction, function code, bytes left to move, data so far, clocks left, and whether it waits for a grant; the bus lock of a read-modify-write instruction, which can be held with no transfer open |

The registers, the instruction cache and the pending exception state are saved
beside these two parts, in the same chunk.

1. A state is cut only between steps, and so between processor clocks. An open
   instruction and an open bus cycle are normal at a cut.
2. An instruction is never run again from its start to restore it. A replay
   would repeat reads that have side effects, such as the interrupt register of
   an adapter, which clears when it is read. The device sees a read once, at the
   clock at which the transfer completes, and the data is then in the bus unit.
3. A transfer that dynamic bus sizing splits is several bus cycles and can be cut
   between any two of them.
4. A read-modify-write transfer keeps the bus until it ends. Whether Alice
   respects that lock is part of U-4908.
5. The frame of a bus error is made from the same data. The software-visible
   frame has its own format and does not expose the saved layout.
6. The instruction boundary is the only place where interrupts and trace are
   taken, apart from the instructions that the manual lists as interruptible in
   the middle.

The crate gives the machine two calls: run for at most n clocks, and complete
the waiting transfer. It never calls the arbiter. The machine crate owns the
arbitration. This is the contract, and it closes KERNEL-GAP 2 of the plan without
a kernel type: other processors of the project have the same shape, and a shared
trait is extracted only when two chips on main have it and a third needs it.
Ticket C-20 fixes the exact Rust form.

### 6. Picture

1. Lisa makes the canonical picture under ADR-0063: one field per emulated
   field, one line of spans per raster line, and the real pixel period in every
   span. A line may mix periods of one, two and four crystal periods.
2. The number of lines is the one the beam made, also when software programs the
   totals. `FIELD_MAX` is set by the ticket that writes the output (L-15).
3. The upper field of an interlaced pair is `Parity::Even`. The long-field bit
   does not decide it by itself; L-15 gives the mapping.
4. The option `interlace` is offered, with `bob` as the default.

### 7. What the first machine (M1) composes

- the PAL and the NTSC profile, with 2 MiB of Chip RAM
- processor, Alice, Lisa, Paula and both interface adapters
- Akiko with its identification, converter and EEPROM lines, and a drive with no
  disc
- the console pad in either connector
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the two 512 KiB ROMs, identified by hash. A launch without
them is refused. Until images are available, M1 is checked with programs written
for this project and placed in the ROM sockets by the test.

What M1 does without, and what software sees instead:

| Left out | Behaviour in M1 |
| --- | --- |
| Expansion connector (ticket B-8) | nothing plugged in: autoconfiguration space reads as unmapped (U-4907), and the path `[8, …]` has no chunk |
| FMV module | absent, as on a console sold without it. It waits for the owner. Its MPEG-1 sound decoder exists as the library `top-mpeg1-audio` |
| CDTV | not a profile of this machine. The owner decides on it separately, and it would have its own ADR |

### 8. Out of scope

Each of these is a later ticket of the plan:

- reading a disc and disc audio, which wait for the Akiko and drive
  specifications (R-2, R-3)
- mouse, joystick and keyboard
- a Play profile
- a free replacement for the ROMs (U-4950)
- any Amiga computer, and the floppy drive

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- The first version of plan decision D4 is replaced: the tick is not the crystal
  period. KERNEL-GAP 1 of the plan is closed by the new domain, with one rate
  and not two.
- The Hertz constants of `top-aga::beam` stay as the nominal values. The machine
  converts chip clocks to ticks from the table in §2.
- Played time has a limit. A state and all the states saved after it share one
  clock, which ends after 532 days of play. The machine then stops with the
  horizon error.
- Savestate identity: a new machine tag, a new lock file and new chunk tags,
  five of them in `shared.lock`. No existing family's identity changes. The five
  shared chips cannot change their layouts for this console alone once a second
  machine uses them.
- Determinism: none. Nothing here reads the host clock.
- Speed: a step per colour clock is 3.5 million steps a second, each with
  several units. The cost is **UNVERIFIED**. The Play profile (plan decision D5)
  is where chips run lazily between events, under the same order.

## Alternatives considered

- **The crystal period as the tick** (plan decision D4), with a saved remainder
  for the disc. It is the cheapest to compute, but no audio sample or sector
  falls on a tick, and each needs its own rounding rule.
- **The exact nominal ratios, one rate for each standard.** The PAL rate would be
  62,567,227,800 and the NTSC rate 2,205,000,000. Both are exact and last years,
  but there are two sets of constants, neither holds 48 kHz, and every consumer
  of an edge must know the standard.
- **The exact nominal ratios in one rate.** It ends after about three hours.
- **A coarser common rate.** 71,533,728,000 lasts 2,985 days, but moves both
  crystals, by 0.7 and 1.3 parts per million, for a horizon nobody needs.
- **Two domains, one for the board and one for the disc.** Every sector delivery
  would compare across domains.
- **One processor instruction per step.** The processor would then have to
  reserve slots ahead of time, and a Copper write in the middle of a long
  instruction would be ordered wrongly.
- **The processor first in the step.** Its request would compete in the colour
  clock in which it was made, so the result would depend on where in that
  clock it asked.
- **One lock file for the whole family.** A second Amiga-family console would
  have to read rows from the file of this one.

## Acceptance tests

- A state or a stream with any earlier domain tag decodes as before, and the new
  tag decodes to the new domain.
- The clock constants give the whole numbers of the tables in §2, and the
  adjusted PAL crystal is within 2 parts per million of the nominal one.
- A second of play gives 44,100 audio samples and 75 sectors, at both standards.
- A synthetic program writes one colour register from the Copper and from the
  processor on neighbouring colour clocks. Two runs give the same picture.
- A processor access that asks during a run of display slots completes in the
  first free one.
- A vertical blank raised at the start of a step is seen at the next instruction
  boundary.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut inside an instruction, between the two halves of a misaligned transfer,
  while the processor waits for a slot, between the read and the write of a
  `TAS`, inside a read of an adapter's interrupt register, inside a Blitter
  line, and between a Copper `WAIT` and its wake-up.
- A machine started a few steps before the horizon runs to the last step that
  fits, then returns the horizon error with its state unchanged.
- The rows of `schemas/cd32.lock` and the five shared rows match the layouts in
  the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3 to 7 has been built or run. The
  processor crate has no execution engine yet, so §5 is a contract and not a
  description.
- No ROM has run on this board.
- Hardware questions: [U-4901](../unknowns/U-4901-cd32-fmode-fetch-slots.md), [U-4902](../unknowns/U-4902-cd32-lisa-pipeline-delays.md), [U-4903](../unknowns/U-4903-cd32-akiko-interrupt-line.md), [U-4904](../unknowns/U-4904-cd32-cia-board-wiring.md), [U-4905](../unknowns/U-4905-cd32-cd-clock-source.md), [U-4907](../unknowns/U-4907-cd32-unmapped-reads.md), [U-4908](../unknowns/U-4908-cd32-ec020-timing-on-chip-bus.md), [U-4961](../unknowns/U-4961-cd32-cia-clock-details.md) and [U-4963](../unknowns/U-4963-cd32-akiko-chip-ram-dma.md).

## References

- Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd edition, chapter 6
  (slot allocation and priority), appendix F (interface adapters).
- Motorola, *MC68020/MC68EC020 User's Manual*, chapters 5, 6 and 8.
