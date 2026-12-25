<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0060 — Dreamcast family

- Status: Accepted, 2026-12-24
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/dc/plan.md) (decisions D1 to D19), [research note](../research/dc/README.md), the specifications in `crates/top-dc`, `crates/top-sh7750`, `crates/top-holly`, `crates/top-pvr2-format`, `crates/top-aica`, `crates/top-gdrom` and `crates/top-maple`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0053](0053-playstation-family.md), [ADR-0056](0056-saturn-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #2829

## Context

The console has one SH-4 processor, a system chip (Holly) that joins the bus
controller, the tile accelerator and the PowerVR2 renderer, a sound chip (AICA)
with its own ARM7DI, a GD-ROM drive behind a packet interface, and four ports of
a serial bus (Maple) for controllers and memory units. Seven kernel-free crates
hold these parts. Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for the processors, the DMA and the devices.

Plan decision D5 gave the processor, the video and the sound a domain each. It
rejected one common tick because it expected the rate not to fit in 64 bits.
That was not calculated, and it is wrong.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-sh7750` | chip | The main processor, with FPU, MMU, store queues and on-chip modules. |
| `top-holly` | chip | System bus, interrupts, sync generator, video output, tile accelerator, Maple transport. |
| `top-pvr2-format` | library | Parameter, region, object list and texture formats. |
| `top-pvr2` | chip | The software renderer. Its input is a snapshot. |
| `top-aica` | chip | Slots, sound DSP, timers, sound interrupts. |
| `top-arm` | chip | The sound processor (`armv3` module). |
| `top-gdrom` | chip | Drive registers, packet commands, drive state. |
| `top-maple` | chip | Frame codec, device trait, controller and other devices. |
| `top-dc` | family | Board: memory map, ROMs, clocks, console profiles, and the wiring between the chips. |
| `top-machine-dc` | machine | The assembly: scheduling, state adapters, media, launch. Not started. |

`top-disc` is a library that the drive and the machine use. No chip names
another chip: the family connects the sound chip to its processor, and Holly to
the renderer.

### 2. Time

Append `DomainId::Dc = 23`. It has one rate for all video modes and regions:
**402,192,000,000 ticks per second**. This is the least common multiple of the
three clocks, so none of them is rounded.

| Edge or interval | Rate | Ticks |
| --- | ---: | ---: |
| Processor core clock | 199.5 MHz | 2,016 |
| Bus clock | 99.75 MHz | 4,032 |
| On-chip module clock | 49.875 MHz | 8,064 |
| Pixel clock, VGA | 27 MHz | 14,896 |
| Pixel clock, 15 kHz modes | 13.5 MHz | 29,792 |
| Line of 858 pixel clocks, VGA | | 12,780,768 |
| Frame of 525 such lines, VGA | | 6,709,903,200 |
| Frame of 525 lines, NTSC interlaced | | 13,419,806,400 |
| Frame of 625 lines of 864 clocks, PAL interlaced | | 16,087,680,000 |
| Audio clock | 33.8688 MHz | 11,875 |
| Sound sample | 44,100 Hz | 9,120,000 |
| Maple bit | 2 MHz | 201,096 |
| Disc sector, 12 times speed | 900 Hz | 446,880,000 |
| Host sample | 48 kHz | 8,379,000 |

This replaces plan decision D5. Comparisons between processor, picture and
sound need no conversion.

**The crystals.** The service manual's clock sheets show two sources for these
clocks. One 13.5 MHz crystal (X302) feeds a clock generator, which gives the
processor's input clock and 54 MHz for Holly. The audio clock, 33.8688 MHz,
comes from the disc drive. The pixel and audio clocks are therefore stated.

**The processor clock is inferred.** The sheets label the generator's output
33.3 and 33.33 MHz, and the processor multiplies it by 6. Consoles run slower
than the 200 MHz this suggests:

| Reading | Processor | Pixel | Audio |
| --- | ---: | ---: | ---: |
| Flycast | 200 MHz | 27 MHz | 33.8688 MHz |
| MAME | 200 MHz | 26.917136 MHz | 33.8688 MHz |
| KallistiOS, stated as measured | 199,499,520 Hz | | |
| Linux, from its module clock of 49,876,504 Hz | 199,506,016 Hz | | |

The last two are 2,502 and 2,470 parts per million below 200 MHz, and 2 below
and 30 above 199.5 MHz. A ratio of 133/54 in the generator gives exactly
33.25 MHz, so 199.5 MHz. No document read states that ratio. MAME marks its
pixel clock as not known: the value is 857 x 524 x 59.94, which counts one
clock per line and one line per frame too few. With 858 and 525 the same product
gives 27 MHz.

**No existing domain fits.** The rate has to be a multiple of all three clocks,
and no rate in `top-time` is.

**The sound processor.** Its clock is U-5250. A divider of 4 or 12 from the audio
clock falls on the grid. With 22.5792 MHz, two thirds of the audio clock, two
periods are 35,625 ticks. The machine then saves the half period, and the grid
stays.

**What is still open.** The generator's ratio is part of U-5280. A corrected
value goes through the rule of ADR-0056 §2: it is rounded to this grid when the
difference is at most 2 parts per million, and it is a new timebase revision. A
larger difference needs a saved remainder or a new domain.

**Horizon.** The rule is that of ADR-0053 §2. The last edge is 530 days of play
after the first.

### 3. Identity

1. The machine tag is `DCST`.
2. The lock file is `schemas/dc.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags start with `DC`. The sound processor keeps the chunk of `top-arm`,
   whose rows stay in `schemas/shared.lock`.
4. The behaviour epoch starts at 1. The identity also carries timebase
   revision 1 (§2) and tie revision 1 (§4).
5. Append one video source, `SourceId::DcHolly = 35`. Its samples are RGB888.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: main RAM, profile, cable, bus owner |
| `[1, 0, 0, 0]` | SH-4 |
| `[2, 0, 0, 0]` | Holly and texture memory; the renderer is `[2, 1, 0, 0]`, the start of its lines and fields `[2, 2, 0, 0]` |
| `[3, 0, 0, 0]` | AICA and sound memory; its processor is `[3, 1, 0, 0]` |
| `[4, 0, 0, 0]` | GD-ROM drive; its lid, the disc inside and the audio frame that plays are `[4, 1, 0, 0]` |
| `[5, p, 0, 0]` | Unit in Maple port p (1 to 4) |
| `[5, p, n, 0]` | Unit in socket n (1 or 2) of the unit in port p |
| `[6, 0, 0, 0]` | Flash ROM |
| `[7, 0, 0, 0]` | Expansion connector on the G2 bus |
| `[8, 0, 0, 0]` | Serial connector |
| `[9, 0, 0, 0]` | Audio path |

### 4. Order inside a step

The SH-4 drives the board. A step is one instruction, or a delayed branch with
its slot.

1. Interrupts are sampled before the step. If one is accepted, the step is the
   exception entry.
2. An access to a device has a position: the start of the step plus the clocks
   already charged to it. Every device whose state the access can observe or
   change first runs to that position.
3. The sound processor runs to the same position when the SH-4 touches sound
   memory or a sound register, and at each sound sample.
4. DMA is served between two parts of a step (item 6), but never between the read
   and the write of TAS.B. The transfers of Holly and of the SH-4 share one bus
   and have it before the processor.
5. When several events fall on the same tick, they are applied in this order:
   sync generator, renderer, tile accelerator, sound chip and its processor,
   drive, Maple, DMA, on-chip modules, interrupt controllers, SH-4. A cause comes
   before the unit that collects it.
6. A cut can fall inside a step. The SH-4 keeps a saved continuation:
   - A step is a series of parts. Each part starts on a core clock and makes at
     most one access outside the processor, at its start. The rest of the part
     is waiting.
   - A part runs when its start is before the cut. Nothing outside the processor
     then carries a tick at or after the cut.
   - The state holds the instruction, the next part, the operands read so far, a
     pending delay slot with its target, and the tick of the next part. This also
     covers exception entry, a cache block transfer and SLEEP.
   - `Composition::normalize_target` of `top-core` accepts the host's target. The
     machine rounds it up there to the next multiple of 2,016 ticks, a core clock.
     That needs no knowledge of the length of a step, and no kernel change.
7. A DMA transfer, a rendering, a drive command and a Maple transfer can be open
   at the cut. Their registers are part of the state.

Items 4 and 5 are a `choice`: no document read gives the winner of a tie. This
order is tie revision 1, and it lives in one function of `top-machine-dc`. A change
is a new revision and a new behaviour epoch. The position of an access inside its
part is a `choice` too (U-5204).

`top-sh7750` runs a whole step in one call today. Its `Cpu::step` becomes a call
that runs one part, before the machine is written.

The time of an instruction in Exact comes from the documented issue rates and
latencies, without a pipeline or cache timing model (plan decision D3, U-5204).

### 5. Picture

1. The renderer works in software and is the Exact model, because programs can
   read its pixels. A renderer on the host's graphics hardware is an option of
   Play and must give the same pixels. An exception needs an entry in
   [HACKS.md](../process/HACKS.md).
2. The canonical picture follows ADR-0063: one field per emulated field, and no
   scaling between resolutions.
3. The option `interlace` is offered, with `bob` as the default.

### 6. What the first machine composes

Milestone 1 ends when the boot ROM reaches its menu without a disc.

- the three console regions, and the VGA, RGB and composite cables
- the SH-4 with its MMU, store queues, timers, DMA and interrupt controller
- Holly with its tile accelerator, and the software renderer
- the AICA with its sound processor
- the drive without a disc or with an open lid
- a controller in any port, with empty sockets
- a generated flash ROM, kept between sessions by the save path of the host
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the 2 MiB boot ROM, identified by hash. A launch without it is
refused, and nothing replaces its system calls. Until an image is available, the
machine is checked with programs written for this project.

Discs came after that milestone: the machine takes the set of discs of a title,
whose hashes are in the identity, and the user opens the lid and changes the disc
at a cut. No program from a disc has run, because that needs a boot ROM.

### 7. Out of scope

Each of these is a later ticket or group of the plan:

- memory units, the vibration pack, keyboard, mouse, light gun and special
  controllers
- the modem and the network adapters
- the Play profile, with its cached interpreter, recompiler and GPU renderer
- the arcade boards that use the same chips

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- The constants of `top-dc::timing` stay in hertz. The machine converts them to
  ticks from the table in §2.
- Timers and instruction budgets per frame differ by 0.25% from emulators that use
  200 MHz. A frame-by-frame comparison with them drifts by that amount. That is
  expected and is not a defect.
- Played time has a limit of 530 days along one line of saved states. The machine
  then stops with the horizon error.
- A state holds about 26 MiB of memory: 16 MiB main, 8 MiB texture and 2 MiB
  sound. The cost for rewind is **UNVERIFIED**.
- A savestate identity is new, and no existing family's identity changes.
- Speed: Exact is not expected to run in real time. The plan reaches full speed
  with the recompiler of Play. The cost is **UNVERIFIED**.
- An access of the SH-4 can end in an exception. The bus contract has to decide
  that before a device is touched. This is gap G6 of the plan.

## Alternatives considered

- **Three domains** (plan decision D5). Every comparison between processor,
  picture and sound would convert between domains, for clocks that share an
  exact tick.
- **The core clock as the tick, with remainders for picture and sound.** The
  session limit would be longer, but no pixel or sample would fall on an edge.
- **529,200,000,000 ticks per second**, for a processor of exactly 200 MHz. Both
  measurements of a console contradict that clock.
- **A grid for both 199.5 and 200 MHz.** It is 25 times finer than this one, and
  the session limit falls to 21 days.
- **A grid twice as fine**, to hold a 22.5792 MHz sound processor without a
  saved half period. It halves the session limit for a clock that is not known
  yet.
- **Letting a step run past the cut.** Refused in ADR-0050 for a reason that holds
  here: host input at the cut would arrive after accesses with a later tick.
- **High-level boot and system calls.** That is a second behaviour to maintain,
  and not the hardware.

## Acceptance tests

- The clock constants of `top-dc` give the whole numbers of the table in §2.
- A synthetic program reads an SH-4 timer at each vertical blank and gets the
  count that follows from §2, in every video mode.
- One second of play gives 44,100 sound samples, whatever the video mode.
- A program on the SH-4 and one on the sound processor write alternating words of
  sound memory. Two runs give the same interleaving.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut at every core clock of a delayed branch with its slot, of a
  read-modify-write, of a cache block transfer and of an exception entry, and
  inside a DMA transfer, a rendering, a drive command and a Maple transfer,
  and during SLEEP.
- A machine started a few steps before the horizon runs to the last step that
  fits, then returns the horizon error with its state unchanged.
- The rows of `schemas/dc.lock` match the layouts in the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3 to 6 has been built or run.
- No boot ROM has run on this board.
- Hardware questions: [U-5204](../unknowns/U-5204-dc-sh4-observable-timing.md), [U-5226](../unknowns/U-5226-dc-ta-dma-timing.md), [U-5228](../unknowns/U-5228-dc-pvr2-render-duration.md), [U-5250](../unknowns/U-5250-dc-aica-arm-clock.md), [U-5261](../unknowns/U-5261-dc-gdrom-drive-timing.md), [U-5271](../unknowns/U-5271-dc-maple-frame-timing.md) and [U-5280](../unknowns/U-5280-dc-board-oscillators.md).

## Correction (2026-12-24) — reference for the picture

Plan decision D1 names the exact software renderer of Flycast as the reference
for pictures. Flycast's current tree has no software renderer. The reference is
`refsw-offline` (<https://github.com/skmp/refsw-offline>), a software renderer
for this chip that draws recorded scenes; it is only read. Where it contradicts
Sega's *System Architecture*, the document wins.
[U-5223](../unknowns/U-5223-dc-isp-tsp-internal-precision.md) lists those
places. Flycast stays the reference for everything else in D1.
