<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0058 — Pippin family

- Status: Accepted, 2026-12-24
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/pippin/plan.md) (decisions D1 to D15), [research note](../research/pippin/README.md), the specifications in `crates/top-pippin` and `crates/top-ppc`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0045](0045-colecovision-family.md), [ADR-0053](0053-playstation-family.md), [ADR-0056](0056-saturn-family.md), [ADR-0060](0060-dreamcast-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #2815

## Context

The console is a small PCI Macintosh: one PowerPC 603, a host bridge that also
controls memory, one I/O controller with interrupts and DMA, a video controller
with its own memory, a SCSI CD-ROM drive, a microcontroller (Cuda) for the
controllers and the clock, an audio codec and flash storage. Three kernel-free
crates exist: `top-softfloat`, `top-ppc` and `top-pippin`. Nothing assembles
them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for the processor, the DMA and the devices.

Two facts make the time grid different from that of the other families:

- Software programs the pixel clock. A generator multiplies and divides a
  crystal by numbers that the system software writes, so there is no fixed set
  of pixel clocks to fit.
- No clock of the board has a document behind it (U-5020). The rates below are
  those of two emulators, and one of these derives from the other.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-softfloat` | library | Floating-point arithmetic without host floats. |
| `top-ppc` | chip | The processor, with FPU, MMU, time base and decrementer. |
| `top-pippin` | family | Memory map, host bridge, I/O controller, video controller, flash, console models. |
| `top-machine-pippin` | machine | The assembly: scheduling, state adapters, media, launch. |

The SCSI, serial, VIA, Cuda, controller bus, audio codec and DMA crates of the
plan are chips or libraries. No chip names another: the family connects them.

### 2. Time

Append `DomainId::Pippin = 26`. It has one rate for every model and output:
**9,702,000,000 ticks per second**. This is the least common multiple of the
processor clock and the 44,100 Hz sound sample, and it also holds a 48 kHz
sample.

| Edge or interval | Rate | Ticks |
| --- | ---: | ---: |
| Processor core clock | 66 MHz | 147 |
| Bus clock, equal to the core clock | 66 MHz | 147 |
| Time base and decrementer, bus clock / 4 | 16.5 MHz | 588 |
| Sound sample | 44,100 Hz | 220,000 |
| Sound sample, half rate | 22,050 Hz | 440,000 |
| Slowest sound rate of the codec | 7,350 Hz | 1,320,000 |
| Disc sector, 4 times speed | 300 Hz | 32,340,000 |
| Disc sector, single speed | 75 Hz | 129,360,000 |
| Disc audio sample | 44,100 Hz | 220,000 |
| One second of the real-time clock | 1 Hz | 9,702,000,000 |
| Host sample | 48 kHz | 202,125 |

The codec divides 22.5792 MHz by 512, 768, 1024, 1280, 1536, 2048, 2560 or
3072. All eight sample periods are whole ticks.

These clocks are not on the grid. Each keeps its exact rate:

| Clock | Rate | Ticks per edge |
| --- | --- | ---: |
| Pixel clock | crystal x N / (D x P), all from registers | 4851 x D x P / (10 x N) with the 20 MHz crystal; P x 336,875 / 1,088 in the pass-through setting |
| VIA timers | 783,360 Hz | 1,684,375 / 136 |
| Cuda | 2,097,152 Hz | 75,796,875 / 16,384 |
| SCSI controller | 50 MHz | 4,851 / 25 |
| Serial controller, line clock (RTxC) | 3,686,400 Hz | 336,875 / 128 |
| Serial controller, system clock (PCLK) | 3,672,000 Hz | 134,750 / 51 |

The VIA, the Cuda and the serial controller count their edges from tick zero,
so they save the tick to which they have run and no remainder. The others save
a remainder.

**Pixel clock.** The generator has a 20 MHz crystal. P is 1, 2, 4 or 8. N and
D are register fields. For a line of H pixels the machine adds H times the
numerator to the remainder and divides once, so an exact line costs one
division. A new setting takes effect at the next pixel edge and the remainder
starts again from zero; that discards less than one tick. Nothing is rounded to
the grid, so a different crystal or divider is a change of data and not of the
timebase. One setting passes a crystal straight through: it is 31.3344 MHz, as
in MAME, the reference. The other reading, and the fact that the numbers which
the system software writes for the three outputs are not known, are in U-5040.

**Serial.** The serial controller is a quiet device in this decision, without a
clock. A line rate comes from its own clock with a saved remainder.

*Amended 2026-12-24 (#4161):* the controller has its two clocks, and its sockets
stay empty. A program that sends a character and waits for the transmitter must
see it leave, and without a clock it never does. Edge n of each clock is at a
fixed function of the absolute tick, so nothing is saved for the clocks
themselves. What the chip counts with them is its state and is saved: the
counter of the rate generator, the character on the line and what is left of it.
The two rates have no document (U-5032).

**Clock of the bus.** The 603 steps its time base once in four bus clocks, and
DingusPPC steps it at 16.5 MHz. That gives a bus of 66 MHz. A 33 MHz bus, which
is also plausible, is 294 ticks with a time base of 1,176. Both are whole
numbers, so U-5020 can be settled without a new grid.

**Corrections.** A corrected fixed rate follows ADR-0056 §2: it is rounded to
this grid when the difference is at most 2 parts per million, and it is a new
timebase revision. A larger difference needs a saved remainder or a new domain.
No rate is rounded today.

**Horizon.** The rule is that of ADR-0053 §2. The last edge is 60 years of play
after the first.

**No existing domain fits.** The rate has to be a multiple of 66 MHz and of
44,100 Hz, and no rate in `top-time` is.

### 3. Identity

1. The machine tag is `PIPN`.
2. The lock file is `schemas/pippin.lock`. The first saved layout creates it,
   and its rows are append-only.
3. Chunk tags start with `PN`.
4. The processor keeps its chunk `P603`, whose rows go in
   `schemas/shared.lock`: later consoles use the same crate. It is the only
   shared chunk. No other family is planned that uses the serial controller,
   the VIA, the SCSI controllers or the codec of this board, so their chunks
   start with `PN`. The CD-ROM target of the planned `top-scsi` is shared with
   other families. The ticket that creates that crate decides its chunk.
5. The behaviour epoch starts at 1. The identity also carries timebase
   revision 1 (§2) and tie revision 1 (§4).
6. Append one video source, `SourceId::PippinVideo = 34`. Its samples are RGB888.
7. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: RAM, host bridge, model |
| `[1, 0, 0, 0]` | Processor |
| `[2, 0, 0, 0]` | Video controller, frame buffer, colour table; the clock generator is `[2, 1, 0, 0]` and the television encoder `[2, 2, 0, 0]` |
| `[3, 0, 0, 0]` | I/O controller: interrupts and DMA channels |
| `[4, c, 0, 0]` | SCSI controller c (1 or 2) |
| `[4, c, 1, n]` | Unit with SCSI number n on that controller |
| `[5, 0, 0, 0]` | VIA; the Cuda is `[5, 1, 0, 0]` |
| `[6, p, 0, 0]` | Unit in controller port p (1 or 2) |
| `[7, 0, 0, 0]` | Audio codec |
| `[8, 0, 0, 0]` | Serial controller; what is plugged into port p is `[8, p, 0, 0]` |
| `[9, 0, 0, 0]` | Flash storage |
| `[10, 0, 0, 0]` | Expansion connector |
| `[11, 0, 0, 0]` | Audio path |

The memory module is an option of the board, not a unit: it has no state but its
contents.

### 4. Order inside a step

The processor drives the board. A step is one instruction or one exception
entry.

1. Interrupts are sampled before the step. If one is accepted, the step is the
   exception entry.
2. An access to a device has a position: the start of the step plus the clocks
   already charged to it. Every device whose state the access can observe or
   change first runs to that position. A read of the time base or the
   decrementer has a position in the same way.
3. DMA is served between two parts of a step (item 5) and has the bus before
   the processor. A DMA write clears a reservation on the same 32 bytes. A
   `stwcx.` tests its reservation and stores in one part.
4. When several events fall on the same tick, they are applied in this order:
   video controller, audio codec, CD-ROM drive, SCSI controllers, Cuda and
   controller ports, VIA, serial controller, DMA channels from 0 to 10,
   interrupt controller, time base and decrementer, processor. A cause comes
   before the unit that collects it.
5. A cut can fall inside a step. The processor keeps a saved continuation, as
   in ADR-0060 §4:
   - A step is a series of parts. Each part starts on a core clock and makes at
     most one access outside the processor, at its start. The rest is waiting.
   - A part runs when its start is before the cut. Nothing outside the
     processor then carries a tick at or after the cut.
   - The state holds the instruction, the next part, the operands and bytes
     moved so far, and the tick of the next part. This covers `lmw`, `stmw`, the
     string instructions, `dcbz`, an unaligned access split in two, and the
     exception that a later part raises.
   - `Composition::normalize_target` rounds the host's target up to the next
     multiple of 147 ticks. No kernel change is needed.
6. A DMA command, a SCSI transfer, a Cuda packet and a disc read can be open at
   the cut. Their registers are part of the state.

Items 3 and 4 are a `choice`: no document read gives the winner of a tie. This
order is tie revision 1, and it lives in one function of `top-machine-pippin`.
A change is a new revision and a new behaviour epoch.

`top-ppc` runs a whole step in one call today, and keeps nothing between two
calls but the registers, the TLB and the interrupt lines. Its `Cpu::step`
becomes a call that runs one part, before the machine is written. That adds
fields to `P603`, so its layout gets a new version.

The time of an instruction in Exact comes from the table in `top-ppc::timing`,
without a pipeline or cache model (plan decision D2).

### 5. Picture

1. The canonical picture follows ADR-0063. The rear switch selects the output:
   one progressive frame for VGA, one field per emulated field for television.
   This replaces the part of plan decision D12 that makes the progressive frame
   canonical for every output.
2. The size comes from the timing registers. The picture is not scaled.
3. The first machine has the VGA position only. The television positions wait
   for U-5040 and U-5041.

### 6. What the first machine composes

The first machine runs programs written for this project, placed in the ROM
socket by the test. It needs no ROM of the console.

- the Atmark, the only model whose memory banks are known, with an optional
  memory module
- the processor with its MMU, time base and decrementer
- the host bridge, with the expansion bus empty but for the I/O controller
- interrupts and DMA channels. *2026-12-24:* the video controller drives input
  `0x1C`, as the firmware of two consoles says (U-5023)
- the video controller with its clock generator, in progressive modes
- one Exact profile
- power on, reset, run, stop, save and restore

The devices join in the order of the plan: VIA and Cuda with the controller
ports, SCSI with an empty drive, the codec, the flash, the quiet serial
controller.

What it refuses:

- **A launch by a user without a ROM.** The user supplies the 4 MiB image. The
  machine accepts only images whose hash is in the firmware table, and says so
  otherwise. The table is empty until R-ROM (#2849) fills it.
- **The @WORLD and the KMP 2000**, until their memory is known (U-5022).
- **A device that is decoded and not modelled.** The run stops with an error
  that names the unit and the address. It does not answer with invented data,
  and it does not raise a machine check that the hardware would not raise.
- **A television output or an interlaced mode**, with an error that names it.

Nothing replaces the ROM or its system calls, and nothing patches it.

### 7. Out of scope

Each of these is a later ticket of the plan:

- the sound of a disc in the output of the codec, and the check that the ROM
  makes on a disc
- television output and its filter
- the modem, the floppy drive of the dock, external SCSI and expansion cards
- the Play profile, with its cached interpreter and recompiler

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- Four units have edges between the ticks. Their edges are at most one tick,
  0.1 ns, from their exact place, and the error does not grow.
- A state holds 6 MiB of memory for a plain Atmark (5 MiB of RAM and 1 MiB of
  video memory) and 22 MiB with a 16 MB module. The cost for rewind is
  **UNVERIFIED**, and rewind stays off until it is measured (plan decision D14).
- A savestate identity is new. The version of `P603` changes before any state
  file with it exists.
- Speed: Exact is not expected to run in real time. The cost is **UNVERIFIED**.

## Alternatives considered

- **97,020,000,000 ticks per second**, which also holds the 20 MHz crystal. The
  pixel clock is that crystal times a ratio, so it would need a remainder
  anyway. The session limit would fall from 60 years to 6.
- **A grid that holds the pixel clock of each output.** The settings are not
  known, and software is free to write others.
- **The core clock as the tick, with a remainder for sound.** The limit would be
  longer than anyone needs, and no sound sample would fall on an edge.
- **A domain each for processor, video and sound.** Every comparison between
  them would convert between domains.
- **Rounding the VIA clock to 12,385 ticks.** It misses by 9 parts per million,
  above the limit of 2.
- **Letting a step run past the cut.** Refused in ADR-0050 and ADR-0060: host
  input at the cut would arrive after accesses with a later tick.
- **A free replacement for the ROM.** It would be a Macintosh system, and not the
  hardware.

## Acceptance tests

- The constants of the timebase give the whole numbers of the table in §2.
- For each setting of N, D and P in a list, one second of play gives the exact
  number of pixels, whatever the cuts.
- One second of play gives 44,100 sound samples and 16,500,000 time base steps.
- A synthetic program reads the time base at each vertical blank and gets the
  count that follows from the timing registers.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut at every core clock of `lmw`, `stmw`, a string store across a page
  boundary that faults, `dcbz`, a `lwarx` and `stwcx.` pair and an exception
  entry, and inside a DMA command.
- A machine started a few steps before the horizon runs to the last step that
  fits, then returns the horizon error with its state unchanged.
- A program that touches a device that is not modelled stops with the name of
  the unit, and two runs stop at the same tick.
- A launch without a ROM, and one with an image of unknown hash, are refused.
- The rows of `schemas/pippin.lock` match the layouts in the code.

## Unverified and open questions

- The devices that join after the picture (§6) are not written.
- No ROM of the console has run on this board.
- Hardware questions: [U-5015](../unknowns/U-5015-ppc603-multiply-clocks.md), [U-5020](../unknowns/U-5020-pippin-clock-tree.md), [U-5022](../unknowns/U-5022-pippin-ram-per-model.md), [U-5023](../unknowns/U-5023-pippin-video-interrupt.md), [U-5025](../unknowns/U-5025-pippin-unmapped-access.md), [U-5040](../unknowns/U-5040-pippin-video-timing.md) and [U-5041](../unknowns/U-5041-pippin-convolution-filter.md).
