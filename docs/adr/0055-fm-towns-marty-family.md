<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0055 — FM Towns Marty family

- Status: Accepted, 2026-12-24
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/marty/plan.md) (decisions D1 to D18), [research note](../research/marty/README.md), the specifications in `crates/top-marty` and `crates/top-i386`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0041](0041-pluggable-connections-mega-drive.md), [ADR-0053](0053-playstation-family.md), [ADR-0060](0060-dreamcast-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #3206

## Context

The console is a reduced FM Towns computer: a 16 MHz 80386SX, 2 MiB of memory, 512
KiB of video memory, a sprite engine that draws into it, an FM chip, an
eight-channel PCM chip, a CD-ROM drive, a floppy drive and an IC card slot. The
processor, the seven support chips and the board's maps, interrupts and timers are
on main as crates that do not know the kernel. Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a time
domain, a machine tag, a lock file and instance paths. It also needs an order for
the processor, the DMA and the devices, and a rule for a host target that falls
inside an instruction. `Cpu::step` in `crates/top-i386/src/cpu.rs` runs a whole
instruction, and a task switch makes dozens of bus cycles.

One scenario fails without that rule. The host asks for tick T. The instruction
that runs at T has a read of the pad port behind T. If the machine finishes the
instruction first, the read misses the input that the host sends at T, and the
same input gives another result when the host picks another T.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-x86` | library | Flag arithmetic and 16-bit address forms of the 8086 family. |
| `top-i386` | chip | The processor. |
| `top-i8259`, `top-i8253`, `top-upd71071`, `top-i8251`, `top-mb8877`, `top-msm58321`, `top-mb87078` | chip | Interrupt controller, interval timer, DMA, serial interface (superseded, see the correction below), floppy controller, clock chip, electronic volume. |
| `top-opn2`, `top-audio` | chip | FM chip; PCM channel logic, once it is split from the Mega CD's output stage (plan decision D13). |
| `top-disc` | library | Disc images. |
| `top-marty` | family | Board: clocks, maps, console timers, video, sprites, CD controller, drives, pads, firmware set, and the wiring between the chips. |
| `top-machine-marty` | machine | The assembly: scheduling, state adapters, media, launch. Not started. |

*Correction, 2026-12-24, accepted by the architecture guardian under the
owner's delegation.* The console has no serial port. Ports `0A00h` to `0A0Bh`
are open (quirk 88 of `top-marty`,
[U-4759](../unknowns/U-4759-marty-serial-ports.md), #3972). The mentions of a
serial interface in §1, §3, §4 and §8 are superseded: no machine uses
`top-i8251`, and path `[11, 0, 0, 0]` stays unused.

No chip names another chip. `top-marty` does not name `top-i386`: the machine
connects the processor's `Bus` to the board.

### 2. Time

Append `DomainId::Marty = 27`. The numbers 24, 25 and 26 belong to ADR-0057,
ADR-0059 and ADR-0058. The grid has one rate, **34,560,000,000 ticks per second**,
for every model and display mode.

| Edge or interval | Rate | Ticks |
| --- | ---: | ---: |
| Processor clock | 16 MHz | 2,160 |
| Video clock of the field generator | 270/11 MHz | 1,408 |
| Line, 1,560 video clocks | | 2,196,480 |
| Field, 262.5 lines | | 576,576,000 |
| Clock of the FM and PCM chips | 8 MHz | 4,320 |
| FM sample, 144 of them | | 622,080 |
| PCM sample, 384 of them | | 1,658,880 |
| Timer channels 0, 1 and 2 | 307.2 kHz | 112,500 |
| Timer channel 4 | 1.2288 MHz | 28,125 |
| Free-running counter, second interval timer | 1 MHz | 34,560 |
| Floppy controller clock | 2 MHz or 1 MHz | 17,280 or 34,560 |
| Disc sector | 75 Hz | 460,800,000 |
| Host sample | 48 kHz | 720,000 |

These clocks are not on the grid. Each keeps its exact rate and a saved remainder
(`top_marty::clock::Divider`), so none of them drifts. That divider takes whole
hertz today; the ticket that adds dot clock 0 gives it a fraction.

| Clock | Rate | Ticks per edge |
| --- | ---: | ---: |
| Disc audio sample | 44,100 Hz | 38,400,000 / 49 |
| Clock chip crystal | 32,768 Hz | 2,109,375 / 2 |
| Display controller, dot clock 0 | 315/11 MHz | 8,448 / 7 |
| Display controller, dot clock 2 | 25.175 MHz | 1,382,400 / 1,007 |
| Display controller, dot clock 3 | 21.0525 MHz | 4,608,000 / 2,807 |

Dot clock 1 is the video clock of the first table.

**Confidence.** The processor clock is a crystal of 32 MHz, `single-source
(MAME)`, divided by two, `official`. The timer rates are `official`. The sound
clock and the length of the field are `single-source (FMT)` and come from
measurements on a console. The value of the video clock is `inferred` from that
length. The dot clocks are U-4705.

**No existing domain fits.** The rate has to be a multiple of all the clocks of
the first table, and 34,560,000,000 is their least common multiple. No rate in
`top-time`, or in an accepted ADR whose domain is not there yet, is a multiple of
it. This includes the profile rates.

**Corrections.** The rule for adjusted rates is that of ADR-0056 §2, with all its
conditions. No rate is adjusted today. This is timebase revision 1. A corrected
rate is a new revision and a new behaviour epoch.

**Horizon.** The rule is that of ADR-0053 §2. The last edge is 6,177 days of play
after the first. A target at or behind the horizon is refused before anything
runs. §5 lets nothing outside the processor go beyond a target, so no step can
cross the horizon.

### 3. Identity

1. The machine tag is `MRTY`.
2. The lock file is `schemas/marty.lock`. The first saved layout of the machine
   creates it, and its rows are append-only.
3. Chunk tags of the board start with `MT`. The memories have no scalar chunk:
   they are memory blocks.
4. Two generic chips have a chunk of their own in `schemas/shared.lock`: `I386`,
   the processor with its prefetch queue and translation buffer, and `M878`, the
   MB87078, which has that tag in its crate.
   The other support chips are plain values inside the chunk of the board unit
   that holds them, as the two timer chips are in `ChannelTimers`. The FM chip
   keeps `OPN2` version 2, whose one row is in `schemas/md.lock`. The Marty adds
   no second row for it.
5. The behaviour epoch starts at 1. The identity also carries timebase revision 1
   (§2) and tie revision 1 (§4). There is one console model, so no field names
   it. A second model adds one.
6. Append one video source, `SourceId::MartyVideo`, value 36. Its samples are
   RGB888, because the 256-colour palette has eight bits for each component. §6
   has the rule for the narrower formats. Sound needs no source id, as in the
   PlayStation family.
7. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: main and sprite memory, map switches, latches, pending reset, waiting non-maskable edge, bus owner, target of the last run |
| `[1, 0, 0, 0]` | Processor; the tick of its next step and the record of an open step (§5) are `[1, 1, 0, 0]` |
| `[2, 0, 0, 0]` | Both interrupt controllers |
| `[3, 0, 0, 0]` | Console timers: both timer chips with their interrupt control, and the second interval timer |
| `[4, 0, 0, 0]` | DMA controller |
| `[5, 0, 0, 0]` | Video: field generator, display controller, palettes, video memory; the sprite engine is `[5, 1, 0, 0]` |
| `[6, 0, 0, 0]` | Sound gates, mixer, converter FIFO and audio path; the FM chip is `[6, 1, 0, 0]`, the PCM chip with wave memory `[6, 2, 0, 0]`, volume chip n `[6, 3, n, 0]` |
| `[7, 0, 0, 0]` | CD controller and drive; `[7, 1, 0, 0]` is for the disc |
| `[8, 0, 0, 0]` | Floppy controller and drive; `[8, 1, 0, 0]` is the floppy: its tag, how each track was written, and the block of the writes (#4240) |
| `[9, 0, 0, 0]` | Output latch of the pad ports; the unit in port p (1 or 2) is `[9, p, 0, 0]` |
| `[10, 0, 0, 0]` | Keyboard controller; the keyboard is `[10, 1, 0, 0]` |
| `[11, 0, 0, 0]` | Serial interface; what is plugged in is `[11, 1, 0, 0]` (superseded, see the correction in §1) |
| `[12, 0, 0, 0]` | IC card slot; the card is `[12, 1, 0, 0]` |
| `[13, 0, 0, 0]` | Settings and backup memory, as memory blocks; the clock chip is `[13, 1, 0, 0]` |
| `[14, 0, 0, 0]` | Not used; the audio path is part of `[6, 0, 0, 0]` |

*Amended 2026-12-24 with the first rows of `schemas/marty.lock` (#4047).* Items 3
to 5 and the table say what the machine saves. The text before had a chunk `MTMM`
for the memories, separate paths for the two drives and for the audio path, and
the console model in the identity. No state with that layout was ever written.

### 4. Order inside a step

The processor drives the board. A step is one call of `Cpu::step`: one
instruction, one element of a repeated string instruction, or the entry into a
handler.

**Position.** Every call that a step makes on the `Bus` trait has a position: the
start of the step plus the clock that the call carries. This is true for reads,
fetches, writes, port cycles, the two acknowledge cycles and the changes of
`hold_allowed`. Positions never go back, neither inside a step nor from one step
to the next. When DMA has the bus, the position of a cycle is the tick at which
the bus is free again, and the delay is part of the wait that the board returns.
For a write, that delays the next cycle and not the processor, which does not wait
for the end of a write.

1. **Boundary.** The start of a step is the end of the step before. The boundary
   is at that end or at the last position of the step before, whichever is later:
   the last write of a step can start behind its end. The board looks at the
   boundary once, in this order: a pending processor reset, a waiting non-maskable
   edge, which it hands over with `Cpu::nmi`, and the level of the maskable line.
   A shutdown of the processor becomes such a reset.
2. **Cycle.** Every device whose state the cycle can observe or change first runs
   to its position, including the events of that tick. The cycle then takes
   effect, and the rest of its length is waiting.
3. **DMA** is one more owner of the bus and takes it between two bus cycles. When
   both want the bus at the same tick, DMA has it. After `hold_allowed(false)` at
   tick t, a request made at or before t is still served, and a later one waits
   until the processor allows a hold again. The processor runs on until it needs
   the bus.
4. **Acknowledge.** The first cycle freezes the request. The second returns the
   vector and does the automatic end of interrupt, as the header of `top-i8259`
   describes the two pulses. The state between the two is saved.
5. **Same tick.** Events are applied in this order: field generator, sprite
   engine, timers, FM and PCM chips, CD controller, floppy controller, keyboard
   and serial interfaces (the last superseded, see the correction in §1), DMA,
   interrupt controllers, processor. A cause comes
   before the unit that collects it.
6. **Halt.** The machine always calls the step at a boundary. If the answer is
   `Halted` or `Shutdown`, the devices run to the next event that can change what
   item 1 looks at, and the next boundary is the first processor clock at or after
   it.

The place of the boundary in item 1, the tie in item 3 and the order of item 5 are
a `choice`: no document read gives them. They are tie revision 1, and live in one
function of `top-machine-marty`. A change is a new revision and a new behaviour
epoch, and it changes no layout.

### 5. A target inside a step

A step starts when its boundary is before the target. Nothing outside the
processor carries a tick at or after the target, as in ADR-0060 §4. The way to get
there is different, because `top-i386` keeps its form of one call for each
instruction (plan decision D4).

There are two forms, and a family chooses by its processor:

- **Parts with a saved continuation** (ADR-0060 §4) fit a processor that makes few
  accesses in an instruction, or that holds too much state to copy for each step,
  such as caches.
- **Copy and record**, the form below, fits a processor whose instructions make
  accesses in many different shapes, and whose state is small enough to copy.

The 386 is of the second kind:

1. At each boundary the machine keeps a copy of the processor, after the hand-over
   of §4 item 1, and the level of the maskable line. During the step it keeps a
   record of every call on the `Bus` trait: the kind, the clock and the answer.
2. The first call whose position is at or after the target does not reach the
   board, and no call after it does. They get fixed answers: data and vector zero,
   and no wait. The discarded attempt is therefore the same on every host. The
   machine throws its result away, code in the prefetch queue included, and
   nothing of it stays in the processor, because the next run starts from the
   copy. The devices then run through the last tick before the target, which means
   that an event at the target itself waits.
3. The step is then *open*. It is also open if all its calls reached the board but
   it ends behind the target. The state holds the copy, the level and the record.
   A step that ends at or before the target, with all its calls before it, is
   complete.
4. The next run makes the same step again, from the copy. The recorded calls are
   answered from the record. They do not reach the board, and they publish no
   event for a debugger. The calls after them go to the board. A device therefore
   sees each access once, at its own tick, and a fetched instruction stays as it
   was fetched, even if DMA has changed that memory since.
5. The processor sees the board only through `Bus`, so the same answers lead to
   the same calls. A call that does not match the record is a defect, and stops
   the machine.
6. A non-maskable edge that arrives during an open step stays in the board until
   the next boundary. A reset that a port write requests does too: it is a latch
   of the board (`SystemState`), and only a boundary consumes it.
7. The record has a fixed capacity, which is part of the layout. The ticket that
   adds it derives the bound from the call paths of `top-i386`: fetches with page
   walks, the operands, a task switch, and an exception during the delivery of
   another up to shutdown. A test compares the bound with the longest steps that
   the vectors and the self-check image make. The machine checks the space before
   a call reaches the board. A repeated string instruction is one step for each
   element, so its length does not count.
8. The host and the debugger see the registers of the start of an open step.
9. A DMA transfer, a sprite pass, a drive command and a disc read can be open at
   the target. Their registers are part of the state.

**The copy** is the whole `Cpu` value of `top-i386`, which is 592 bytes on a
64-bit host today:

| Part | Bytes |
| --- | ---: |
| Registers: general, flags, control, debug and test registers, and the segment and table registers with their descriptor caches | 200 |
| Translation buffer, 32 entries | 264 |
| Prefetch queue with the clock of each word | 116 |
| Halt and hold state, pending traps, non-maskable edge, clocks of a repeated string | 12 |

The translation buffer is the largest part, and only a page walk, a flush or a
test register changes it. It is the first thing to take out of the copy if PERF1
finds the copy too expensive.

The rule holds for a target on any tick, so the machine does not round it. The
stoppable driver of `top-core` needs that: it chooses its own cut and does not
call `normalize_target`. A debugger event of a bus cycle carries the tick of that
cycle, and an event of an instruction the tick of its boundary. A stop on an
access has its cut one tick after it, so the access has happened and the step is
open.

### 6. Picture

1. The canonical picture follows ADR-0063: one field per emulated field, and no
   scaling between display modes. The field has 262.5 lines in every mode.
2. The display controller walks inside that field. Modes of 24 and 31 kHz show
   every other line of the controller in each field, so their two fields have
   different parity, `single-source (Geartowns)`. The placement is that of the
   reference emulator (U-4704).
3. The software renderer is the Exact model. Sprites are drawn into the emulated
   video memory over time, because programs can see that.
4. A component of five bits becomes eight by repeating its three upper bits below
   it, and a component of four bits by repeating all four. Both Geartowns and
   Tsugaru do so. What the console's converter does with the lower bits is not
   known, so this is a `choice`.
5. The option `interlace` is offered, with `bob` as the default.
6. A field holds the clocks between the edges of the layers. The rest of the
   raster is blank and is not given. A dot takes whole ticks, rounded down, so the
   last dots of a line stand up to two dots too far left.
7. The field that starts with a whole television line has the parity `Even`, and
   the other one `Odd`. Both are `Progressive` in a 15 kHz mode without a field
   offset. If software changes this inside a field, one line of an interlaced
   picture is enough for a parity.
8. A field is complete one tick before its end, where no bus cycle can be, so a
   run to the end of a field gives all of it.

*Items 6 to 8 were added 2026-12-24 with the output of the machine (#4055).*

### 7. What the first machine composes

The first machine is reached when the system ROM runs to its menu, with no disc,
and a state can be saved and restored. In the plan this needs the tickets BOOT2
and MACH3. Milestone 1 of the plan has no machine.

- the models FM Towns Marty, Marty 2 and TC Marty as one profile
- the processor, the support chips, the maps, the interrupts and the timers
- the video with its sprites, the FM and PCM chips and the mixer
- the CD controller and the floppy controller with their commands, but with empty
  drives, and an empty card slot
- *added 2026-12-24 (#4240):* a floppy in the drive from power-on, with what the
  console writes on it. A state holds the SHA-256 of its image as a tag, which is
  not identity, and the writes as differences to the image, by the rules T2, T3 and
  W1 of ADR-0070. The block of the writes has a fixed size, for a format of the
  whole floppy at the longest turn, and is there without a floppy too
- a pad in either port, and the keyboard controller without a keyboard
- settings memory, backup memory and the clock chip. The host gives the date once,
  at power on, as an input of the launch, or what the battery kept: the bytes of
  the two memories, and the registers of the clock with its running second. They are not identity, because
  a state brings its own (added 2026-12-24, #4234)
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the firmware in either packaging, and each part is identified by
its hash. A launch without a required part is refused. Until an image is
available, the machine is checked with programs written for this project.

### 8. Out of scope

Each of these is a later ticket of the plan, or no part of it:

- giving a disc to the machine, disc audio, and media changes. The
  controllers have their transfer paths by then, tested without the machine
- the waits that the sprite engine, the display and refresh put on the processor.
  They come with MACH2, which raises the behaviour epoch if a state file has been
  published by then
- mouse, keyboard, six-button pad, IC cards and serial devices (the last
  superseded, see the correction in §1)
- the Car Marty and the memory expansion
- a Play profile, which PERF1 decides
- a free replacement for the firmware (U-4717)
- the FM Towns computers

## Consequences

- One value is appended to `DomainId` and later one to `SourceId`, with the
  decoders that list them. Existing values keep their meaning.
- `top_marty::clock` keeps its constants. A test in the machine compares them with
  the timebase in `top-time`, because the family crate does not name it.
- The interpreter needs no change to stop at any tick. The price is a copy of the
  processor and a record for each step, and one repeated call for each target that
  leaves a step open.
- The first machine makes the copy at every step. Without it there is no way back
  once a call falls at or after the target. PERF1 may leave it out only with a
  proven bound in ticks for the step. That bound includes the longest wait that
  the board can impose at that boundary, so a step is never without a copy while a
  DMA transfer is armed. A test has to try to break the bound.
- A state holds about 2.7 MiB of memory: 2 MiB main, 512 KiB video, 128 KiB
  sprite, 64 KiB wave and 32 KiB battery-backed, and the buffers of the drives.
  *Amended 2026-12-24 (#4240):* the writes on a floppy add 2.2 MiB, so the capacity
  is 5 MiB. That is above the 4 MiB of ADR-0071 §5.4 and §7 S1: rewind is off by
  default and run-ahead is not listed until the family has its measured rows. A
  console without writes on a floppy has no page of the block in a file or in the
  history, because all are at their origin. It pays only for their bookkeeping: 72
  bytes of page map in a file, and a stamp for each page in memory.
- A savestate identity is new, and no existing family's identity changes.
- Determinism: the record holds only what the emulated board answered.
- Speed: every access outside main memory brings devices up to date. The cost is
  **UNVERIFIED** until PERF1.

## Alternatives considered

- **A processor that runs in parts, with a saved continuation**, as ADR-0058,
  ADR-0059 and ADR-0060 decide for theirs. Those processors make one or two
  accesses in most instructions. The 386 has gates, stack switches, page walks and
  task switches, with a different place to stop after each access. Every one of
  them would be a new saved shape, in a processor that passes its test suites in
  the present form. The record gives the same guarantee to the outside.
- **State cuts between steps only**, as in ADR-0053. Host input at the target
  would arrive after accesses with a later tick. A task switch or a wait for DMA
  makes that gap long.
- **Running the step again without a record.** It would repeat reads with side
  effects: the reset cause, the PCM interrupt flags and the CD data port change
  when they are read.
- **A grid that also holds 44,100 Hz.** It is 49 times finer, and the last edge
  comes after 126 days. Disc audio can use a remainder, because no program can see
  the tick of a single sample.
- **A grid that also holds the clock chip.** Twice as fine, for a clock whose
  registers change once a second.
- **Three domains**, one for each crystal. Every comparison between processor,
  timers and picture would convert between them.
- **The processor clock as the tick.** No line, timer or sound edge would be
  whole.

## Acceptance tests

- The constants of `top_marty::clock` and the timebase give the whole numbers of
  the table in §2.
- One second of play gives 44,100 disc audio samples and leaves no remainder.
- A synthetic program reads the free-running counter at each vertical interrupt.
  The differences add up to 50,050 for each three fields.
- Save, restore and run gives the same state as an uninterrupted run, with the
  target at every tick at which a call starts, and one tick before and after, of a
  doubleword access at an odd address, of a locked read and write, of an interrupt
  entry through a gate with a stack switch, of a page walk and of a task switch.
  The same with the target between the two acknowledge cycles, between the end of
  a step and its last write, and between a change of `hold_allowed` and the cycle
  after it.
- The same with a DMA write, after the target, to code that the open step has
  fetched already.
- A non-maskable edge and a reset request that arrive in an open step take effect
  once, at the next boundary. `HLT` with the single-step flag set traps.
- With the target at every clock of a read that has a side effect, the device sees
  that read once.
- An input that arrives at a target inside a step is seen by the later accesses of
  that step and not by the earlier ones.
- A machine near the horizon runs to the last live target. A target behind it is
  refused, and the state does not change.
- The rows of `schemas/marty.lock` match the layouts in the code.

## Unverified and open questions

- **UNVERIFIED**: the machine has run synthetic programs only. The session, the
  media and the debugger of §§5 to 7 are not written.
- **UNVERIFIED**: no firmware has run on this board.
- Hardware questions: [U-4700](../unknowns/U-4700-marty-386-features-used.md),
  [U-4704](../unknowns/U-4704-marty-high-rate-modes-in-ntsc-field.md),
  [U-4705](../unknowns/U-4705-marty-dot-clock-origin.md),
  [U-4710](../unknowns/U-4710-marty-dma-address-translation.md),
  [U-4717](../unknowns/U-4717-marty-free-firmware.md),
  [U-4718](../unknowns/U-4718-marty-test-run-logs.md) and
  [U-4737](../unknowns/U-4737-i386sx-prefetch-queue-clocks.md).
