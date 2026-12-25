<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0056 — Saturn family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/saturn/plan.md) (decisions D1 to D18), [research note](../research/saturn/README.md), the specifications in `crates/top-saturn`, `crates/top-scu`, `crates/top-smpc`, `crates/top-vdp1`, `crates/top-vdp2`, `crates/top-scsp` and `crates/top-cdblock`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0032](0032-multi-master-dma-arbitration.md), [ADR-0044](0044-draw-list-enhancement-contract.md), [ADR-0045](0045-colecovision-family.md), [ADR-0053](0053-playstation-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #2847

## Context

The console has two SH7604 processors on one bus, a system control unit (SCU)
with DMA, a DSP and two timers, two video chips, a sound chip with its own
68EC000, a microcontroller for reset, clock and controllers (SMPC), and a CD
block that is a computer of its own. Seven kernel-free crates hold these
parts. Nothing assembles them.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for the two processors, the DMA and the devices.

Three groups of clocks are not locked to each other:

- The system clock, for the processors, the SCU and both video chips. The SMPC
  switches it at run time between two rates, so that a line lasts the same time
  with 320 and with 352 dots.
- The audio clock, 22,579,200 Hz, for the sound chip and its processor.
- The SMPC's two clocks, 4 MHz and 32,768 Hz.

Plan decision D3 gave each group its own domain, and one of those domains
changed its rate while running. That was kernel gap G2 of the plan.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-sh7604` | chip | Both main processors, with cache, DMA controller and peripherals. |
| `top-m68000` | chip | The sound processor. |
| `top-scu` | chip | DMA levels, DSP, timers, interrupt controller, A-bus and B-bus settings. |
| `top-smpc` | chip | Commands, peripheral protocol, real-time clock. |
| `top-vdp1` | chip | Command list, software rasteriser, frame buffers. |
| `top-vdp2` | chip | Raster counters, planes, windows, priority, colour calculation. |
| `top-scsp` | chip | Slots, timers, sound DSP, sound interrupts. |
| `top-cdblock` | chip | Host registers, commands, selector and reports of the CD block. |
| `top-saturn` | family | Kernel-free board: memory map, access costs, interrupt wiring, clocks, backup RAM, console profiles, controllers. |
| `top-machine-saturn` | machine | The assembly: scheduling, arbitration, state adapters, media, launch. It uses the public kernel API. |

`top-disc` is a library used by the machine and the CD block. The `top-systems`
facade re-exports the assembly as `saturn` when the machine runs.

### 2. Time

Append `DomainId::Saturn = 22`. The value 21 is the CD-i family (ADR-0054).
The rate depends on the video standard, as the rate of `DomainId::Psx` depends on
the model. `SaturnTimebase` carries the
standard, and a stream or a state cut binds the standard as well as the tag.

| Edge or interval, in ticks | NTSC | PAL |
| --- | ---: | ---: |
| Ticks per second | 578,196,864,000 | 1,281,934,080,000 |
| System clock, 352-dot setting | 20,191 | 45,079 |
| System clock, 320-dot setting | 21,515 | 48,035 |
| Dot, normal and high resolution | 4 and 2 system clocks | 4 and 2 system clocks |
| SCU DSP instruction | 2 system clocks | 2 system clocks |
| Line, 1,820 or 1,708 system clocks | 36,747,620 | 82,043,780 |
| Field without interlace, 263 or 313 lines | 9,664,624,060 | 25,679,703,140 |
| Sound processor clock, 11,289,600 Hz | 51,215 | 113,550 |
| Sound sample, 44,100 Hz | 13,111,040 | 29,068,800 |
| Disc sector, double speed | 3,854,645,760 | 8,546,227,200 |
| SMPC clock, 4 MHz | 144,549 | 320,484 |
| SMPC real-time clock, 32,768 Hz | 17,645,168 | 39,121,523 |
| Host sample, 48 kHz | 12,045,768 | 26,706,960 |
| Days of play before the last edge | 369 | 166 |

**One domain, one rate.** A clock change does not touch the tick or its rate.
It changes the number of ticks in a system clock. The two settings are 61 and 65
times one base, 331 ticks on NTSC and 739 on PAL, so a line has the same whole
number of ticks in both. This replaces plan decision D3 and closes gap G2
without a kernel change. The consequence for the processor crate is gap G3: the
clock period of `top-sh7604` must be a value that can change between two
instructions, not a constant.

> **Note, 2026-12-24.** Gap G3 is closed without a change to `top-sh7604`. Each
> processor counts its own clocks, and `top-machine-saturn::processor` converts
> them with one saved origin that both share: domain tick, clock count, ticks
> per clock, and the ticks per clock before the origin. A clock change moves the
> origin to the clock that the processor ahead has reached. The other finishes
> the clocks up to that edge at their old length, so no access goes back in
> time. Every instant that crosses is a whole number of system clocks, so the
> conversion is exact. The sound, SMPC and CD clocks keep their own time, and
> only the instant at which a processor's pin sees them is rounded, up to the
> next clock edge. The delay is at most 21,514 ticks on NTSC and 48,034 on PAL,
> under 38 ns. Prototype passed: `time_does_not_go_back_around_a_change`,
> `a_clock_change_adds_and_loses_no_clock`,
> `both_processors_take_the_new_clock_at_the_same_edge`,
> `a_state_cut_around_a_change_goes_on_the_same` and
> `an_interrupt_of_another_clock_is_taken_after_its_instant`.
>
> A change that comes before both processors have passed the last edge is kept,
> saved, and made at the first step at which they have. The program does not see
> this: the SMPC command ends with its documented timing and status. A program
> cannot reach the case either. The command takes 100 ms or more (SMPC User's
> Manual ST-169-R1, p. 18), at least 2.6 million clocks, and the processors are
> never further apart than one instruction with its waits. On the hardware the
> command also switches the slave off, puts VDP1, VDP2, SCU and SCSP in their
> power-on state, keeps the CD block and the work RAM, and loses the VRAM (pp.
> 30 and 31). The old length for the processor behind is the general case, which
> the model keeps correct whether or not software can reach it. Tests:
> `a_second_change_waits_for_both_processors_and_is_then_made` and
> `a_slave_that_is_off_holds_no_change_up`.

> **Note, 2026-12-24, NMI.** `top-sh7604` takes NMI as a level and finds the
> edge by comparison. ADR-0004 §2.3 asks for a received edge with an identity,
> so this deviates from its form. The purpose, that no edge is lost and none is
> taken twice, is kept by the board. The line of the master is board state
> (level and tick of the last change), and the board shows the processor both
> edges at their clock before the processor runs on. The low time is three
> clocks, the shortest pulse in the SH7604 Hardware Manual (table 15.5), because
> no document gives the SMPC's own (U-4852). A second edge before the first is
> taken adds nothing. The manual shows one request, cleared when it is taken
> (section 5.7, figure 5.10), and does not mention a second edge that is kept.
> Tests: `the_shortest_nmi_pulse_is_taken_exactly_once`,
> `a_state_cut_inside_an_nmi_pulse_gives_one_nmi` and
> `a_second_pulse_before_the_first_is_taken_adds_nothing`. The received form
> comes with issue #3684.

**The ratios are a modelling choice**, because the hardware has none between
these oscillators. The audio clock is exact and the others are rounded to it:

| Clock | Value in this grid | Difference from the value in the board crate |
| --- | ---: | ---: |
| NTSC system clock, 352-dot setting | 28,636,365.91 Hz | 0.08 parts per million |
| PAL system clock, 352-dot setting | 28,437,500.39 Hz | 0.01 parts per million |
| SMPC, 4 MHz | 4,000,006 Hz and 3,999,994 Hz | 1.5 parts per million |
| SMPC, 32,768 Hz | the same to six decimals | 0.02 parts per million at most |

All are far below the tolerance of a crystal.

**When a nominal rate may be adjusted.** This refines the ruling on issue #3063,
which said that no oscillator is rounded to another:

- A nominal rate may be adjusted to fit one common grid only when the adjustment
  is at most 2 parts per million and far inside the tolerance of the part, every
  clock is then a whole number of ticks, and the record lists each adjusted value
  beside its nominal one. The table above is that list.
- The set of adjusted values is timebase revision 1 in the machine identity. A
  change is a new revision and a new behaviour epoch, never an edit.
- A clock that would need more than that goes on a saved rational remainder, as
  the UART in ADR-0054 does, or gets its own domain (ADR-0028 §1).

**What is still open.** The larger question is U-4800: the manuals print rounded
system clocks, and two of them disagree by 0.1 percent for the 320-dot setting.
The table uses the values that give one line time for both settings. If U-4800
is settled otherwise, that is a new timebase revision. One second of the
real-time clock is 32,768 of its periods, so emulated and played time agree.

**The low-level CD block** is a later option (plan decision D7). Its 20 MHz
processor clock is not on this grid. The ticket that adds it computes the
adjustment, and takes a saved remainder if it is over 2 parts per million.

**Horizon.** The rule is the one of ADR-0053 §2: `u64::MAX` is the sentinel, the
exclusive live horizon is one second before it, nothing wraps or rebases, and a
step that would cross it returns a deterministic error before it commits
anything.

**No existing domain fits.** The grid has to be a multiple of the sound
processor clock, and of 61 times the fast system clock within the tolerance of a
crystal. Of the rates in `top-time`, only the three of `Psx` hold the audio
clock, and the best of them misses the system clock by 162 parts per million.

### 3. Identity

1. The machine tag is `SATN`.
2. The lock file is `schemas/saturn.lock`. The first saved layout creates it,
   and its rows are append-only.
3. Chunk tags start with `SA`. The two shared processors keep their own chunks
   and state visitors, and their rows stay in `schemas/shared.lock`.
4. The behaviour epoch starts at 1. The identity also carries timebase revision 1
   (§2) and tie revision 1 (§4).
5. Append one video source, `SourceId::SaturnVdp2`, with the next free value at
   merge. Its samples are RGB888: the chip adds and blends colours of eight bits
   for each component. Sound needs no source id, as in the PlayStation family.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: both work RAMs, clock setting, bus owner, inter-processor signals |
| `[1, 1, 0, 0]` | Master SH7604 |
| `[1, 2, 0, 0]` | Slave SH7604 |
| `[2, 0, 0, 0]` | SCU |
| `[3, 0, 0, 0]` | SMPC |
| `[3, p, 0, 0]` | Unit in controller connector p (1 or 2) |
| `[3, p, n, 0]` | Unit in socket n (1 to 6) of a multitap in connector p |
| `[4, 0, 0, 0]` | VDP1, its video RAM and both frame buffers |
| `[5, 0, 0, 0]` | VDP2, its video RAM and colour RAM |
| `[6, 0, 0, 0]` | SCSP and sound RAM; the 68EC000 is `[6, 1, 0, 0]` |
| `[7, 0, 0, 0]` | CD block; the drive is `[7, 1, 0, 0]` and a Video CD card `[7, 2, 0, 0]` |
| `[8, 0, 0, 0]` | Cartridge slot; what is plugged in is `[8, 1, 0, 0]` |
| `[9, 0, 0, 0]` | Internal backup RAM |
| `[10, 0, 0, 0]` | Audio path |

### 4. Order inside a step

The two main processors drive the board. A step is one instruction of one of
them.

1. The processor whose clock is behind runs next. On a tie the master runs.
2. The interrupt inputs are sampled before the instruction. If one is accepted,
   the step is the exception entry.
3. Each access to the shared bus has a position: the start of the instruction
   plus the clocks already charged to it, moved to the time at which the bus is
   free. Every device whose state the access can observe or change first runs to
   that position. The access then takes effect, and it holds the bus for the
   cost in `top-saturn::bus`. An access that the processor's cache or on-chip
   registers answer does not use the bus.
4. SCU DMA is served between instructions and is one more owner of the same bus.
   When it and a processor want the bus at the same tick, the DMA has it. A
   transfer between the A-bus and the B-bus leaves the processors running until
   they need the SCU.
5. A reset or a clock change by the SMPC takes effect between two steps. After a
   clock change both processors use the new period from the same tick.
6. When several events fall on the same tick, they are applied in this order:
   VDP2 counters, VDP1, SCSP and its processor, CD block, SMPC, SCU timers and
   DSP, SCU DMA, SCU interrupt controller, slave, master. A cause therefore
   comes before the unit that collects it, and a request before the processor
   that sees it.
7. A state is cut between steps only. An SCU transfer, a VDP1 drawing and an
   SMPC command can be open at the cut. Their registers are part of the state.

Items 1, 4 and 6 are a `choice`: no document gives the hand-over cost or the
winner of a tie (U-4803). Item 3 follows the reading of the reference emulator
recorded in `top-saturn::bus`. This order is tie revision 1 in the machine
identity. A change of order is a new revision and a new behaviour epoch, and it
changes no layout. The order of item 6 lives in one place in the machine.

Because a step is a whole instruction, a write of one processor can be seen by
the other at most one instruction early or late. The bus position of item 3
keeps the cost right. Exact order inside an instruction needs a processor that
can stop between two accesses, and can come later with a new epoch.

> **Note, 2026-12-24, the machine on the kernel.** `top_systems::saturn` runs
> the machine to a cut and saves it. The machine stands at the earliest instant
> at which an owner of the bus or a device has something left to do. A request
> that waits counts at the start that it can have, so a long transfer moves the
> machine on. A run ends with the first step that reaches the target, and steps
> do not depend on the target, so any instant can be a cut (item 7). A target
> needs four lines before the horizon of §2: the two of a step, and two that a
> part can be ahead.
>
> The identity has the values of §3. The sound processor keeps its own chunk
> `M68K` and visitor, as the main processors do (§3.3). The memory blocks have
> the paths of §3.6, so the internal backup RAM is `[9, 0, 0, 0]`. At power on
> each memory has the fill of ADR-0003 §9, and the two work RAMs of 1 MiB have
> that of ADR-0071 §2.2. A console with a save file has that file in the backup
> RAM. The memories have 5 MiB, so the rule of ADR-0071 for large states holds
> for rewind and run-ahead. Picture and sound output is a later step.

> **Note, 2026-12-24, the step loop.** `top-sh7604` can stop between two
> accesses, so the machine uses that from the start. A step is one stop point of
> a processor, one access of a DMA controller, one unit of an SCU transfer, or
> the device events before the next owner. Items 1 to 6 hold for this step, and
> an access of one processor is seen by the other in its place, not up to an
> instruction early or late.
>
> Item 3 has one more case. If an SCU transfer could start no later than the
> access, or an event asks for a reset or a clock change, the access is refused.
> Nothing has happened, the request stays in the saved state of the processor,
> and it is made again when the processor is next. The write half of a `TAS`
> does not give way to a transfer.
>
> The horizon error of §2 comes while two lines are left, because a step is
> decided before its length is known and is never longer than that. The machine
> is then unchanged. Tests: `the_last_step_before_the_horizon_is_followed_by_an_error`,
> `a_late_slave_starts_at_the_clock_of_the_master`,
> `a_cut_between_an_interrupt_and_its_acceptance_changes_nothing`,
> `a_cut_while_the_slave_is_held_changes_nothing` and
> `a_forged_clock_or_nmi_line_is_refused`.

### 5. Picture

1. VDP1 draws into its emulated frame buffers in software, and that is the Exact
   model. Software can read those buffers. The draw list of ADR-0044 is not used
   and not extended here. A path on the host's graphics hardware is later kernel
   work.
2. VDP2 makes the canonical picture under ADR-0063: one field per emulated
   field, one line of spans per raster line, the real dot period in every span,
   and no scaling between 320, 352, 640 and 704 dots.
3. Border lines are part of the field, so its height does not change with the
   display height register: 240 lines on NTSC and 288 on PAL.
4. The field that the chip calls odd shows the upper row of each pair. The
   family maps it to `Parity::Even`, which ADR-0063 §4.2 defines as the upper
   row.
5. The option `interlace` is offered, with `bob` as the default.

### 6. What the first machine (M1) composes

- the console profiles of `top-saturn`, both video standards
- both processors, the SCU with its DSP and DMA, and the SMPC
- VDP1 and VDP2, and the SCSP with its processor
- the CD block without a disc or with an open lid
- a digital pad in either connector, and an empty cartridge slot
- the internal backup RAM, kept between sessions by the save path of the host
- one Exact profile
- power on, reset, run, stop, save and restore

The user supplies the 512 KiB boot ROM, identified by hash. A launch without it
is refused. Until an image is available, M1 is checked with programs written for
this project and placed in the boot ROM socket by the test.

### 7. Out of scope

Each of these is a later ticket of the plan:

- reading a disc, disc audio, and disc authentication
- cartridges, analog controllers, the multitap and the light gun
- the Video CD card and the low-level CD block
- the 31 kHz display modes
- a Play profile, which is block-timed (plan decision D14, gap G6)
- a high-level replacement for the boot ROM, which plan decision D11 excludes

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- `top-sh7604` needs its clock period as a parameter that can change at run
  time, with today's constant as the 32X value. No saved layout of the 32X may
  change.
- The Hertz constants of `top-saturn::timing` stay as the nominal values. The
  machine converts chip clocks to ticks from the table above.
- Note, 2026-12-24: the second item above no longer holds. `top-sh7604` keeps its
  constant, and no part of the 32X moves (note in §2). Its requests still carry
  the Mega Drive label, which `docs/process/HACKS.md` registers.
- Played time has a limit. A state and all the states saved after it share one
  clock, which ends after 369 days of play on NTSC and 166 on PAL. The machine
  then stops with the horizon error.
- A state holds about 5 MiB of memory. The cost for rewind is **UNVERIFIED**.
- Savestate identity: a new tag, a new lock file and new chunk tags. No existing
  family's identity changes.
- The machine stays deterministic. The real-time clock starts at a value given at
  launch and counts emulated time, never the clock of the host (gap G8 of the plan).
- Speed: the cost of the machine is **UNVERIFIED**. Item 3 of §4 allows lazy
  devices, so a step that stays in its cache does not advance them.

## Alternatives considered

- **Separate domains with a rate that changes at run time** (plan decision D3).
  It needs a kernel change, and every comparison between sound, picture and
  processor would convert between domains.
- **The exact nominal ratios.** On NTSC the exact grid ends after 99 days
  of play. On PAL it ends after about a week.
- **The system clock as the tick, with a remainder for sound.** The tick would
  change its length at a clock change, and no sample would fall on an edge.
- **One rate for both standards.** A common multiple is too fine for a 64-bit
  edge.
- **A slave that runs in fixed slices behind the master.** Both processors poll
  the same RAM, so the slice length would be visible to software. That is a Play
  technique and not the reference.

## Acceptance tests

- The clock constants give the whole numbers of the table in §2.
- A synthetic program changes the clock in the middle of a session. The line
  time before and after it is the same, and no sound sample moves.
- Both processors count loops for one field, and the counts agree with the
  access costs of `top-saturn::bus`.
- A program on each processor increments its own word of shared RAM. Two runs
  give the same interleaving.
- A program starts an SCU transfer and reads a free-running timer before and
  after it.
- A vertical blank that falls inside an instruction is seen before the next
  instruction of the master, and the slave receives its own level.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut in a branch delay slot, inside an SCU transfer, inside a VDP1 command,
  inside an SMPC command, and between a clock change and the next line.
- A machine started a few steps before the horizon runs to the last step that
  fits, then returns the horizon error with its state unchanged.
- The rows of `schemas/saturn.lock` match the layouts in the code.

## Unverified and open questions

- No boot ROM has run on this board.
- Hardware questions: [U-4800](../unknowns/U-4800-saturn-system-clock-rationals.md), [U-4801](../unknowns/U-4801-saturn-unmapped-and-mirrors.md), [U-4802](../unknowns/U-4802-saturn-blanking-and-interrupt-dots.md), [U-4803](../unknowns/U-4803-saturn-cpu-bus-hand-over.md), [U-4804](../unknowns/U-4804-saturn-bus-access-times.md), [U-4812](../unknowns/U-4812-saturn-vdp1-drawing-time.md), [U-4850](../unknowns/U-4850-saturn-smpc-command-durations.md), [U-4851](../unknowns/U-4851-saturn-clock-change-settling.md) and [U-4860](../unknowns/U-4860-saturn-cd-block-timing.md).
