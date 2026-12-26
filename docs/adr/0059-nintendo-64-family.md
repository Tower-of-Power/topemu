<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0059 — Nintendo 64 family

- Status: Accepted, with a 2026-12-26 implementation note in §9.
  [ADR-0076](0076-execution-profiles-and-downgrade.md) amends §9 on classification, default and claims.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/n64/plan.md) (decisions D1 to D17), [hardware note](../research/n64/hardware.md), the specifications in `crates/top-n64`, `crates/top-vr4300`, `crates/top-rsp`, `crates/top-rdp` and `crates/top-joybus`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0041](0041-pluggable-connections-mega-drive.md), [ADR-0053](0053-playstation-family.md), [ADR-0056](0056-saturn-family.md), [ADR-0060](0060-dreamcast-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), epic #2822

## Context

The console has a VR4300 processor and one large chip, the RCP. The RCP holds a
programmable signal processor (RSP), a rasteriser (RDP) and the interfaces for
video, audio, cartridge, serial devices and memory. A third chip, the PIF,
starts the processor and talks to controllers and to the cartridge's boot chip.
Five kernel-free crates hold these parts, with unit tests. Nothing assembles
them, and the drawing half of the RDP is not written.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs an
order for the processor, the RSP and the RDP, which share one memory.

Plan decision D13 took the video clock as a second time domain beside a master
tick of 187.5 MHz. A common grid exists, so this record replaces that part.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-softfloat` | library | Integer floating-point arithmetic. |
| `top-vr4300` | chip | The processor, with FPU, caches and translation buffer. |
| `top-rsp` | chip | Scalar core, vector unit, clock count, SP registers. |
| `top-rdp` | chip | Command fetch and decode, texture memory, software rasteriser. No host type appears in it. |
| `top-joybus` | chip | Frame codec, controllers, EEPROM, paks. |
| `top-n64` | family | Board: memory map, RDRAM with hidden bits, MI, VI, AI, PI, SI, PIF, boot chips, cartridge. |
| `top-machine-n64` | machine | The assembly: scheduling, state adapters, media, launch. Not started. |

No chip names another chip. The family connects the RSP to the RDP, and both to
RDRAM.

### 2. Time

Append `DomainId::N64 = 25`. The rate is selected by the video standard of the
powered console:

| | NTSC | PAL | MPAL |
| --- | ---: | ---: | ---: |
| Ticks per second | 267,750,000,000 | 339,750,000,000 | 843,750,000,000 |
| Processor clock, 93.75 MHz | 2,856 | 3,624 | 9,000 |
| `Count` step, 46.875 MHz | 5,712 | 7,248 | 18,000 |
| RCP clock, 62.5 MHz (RSP, RDP, PI, SI) | 4,284 | 5,436 | 13,500 |
| Video clock (VI and AI) | 5,500 | 6,842 | 17,351 |
| Line of 3,094, 3,178 or 3,090 video clocks | 17,017,000 | 21,743,876 | 53,614,590 |
| Progressive field of 263 lines | 4,475,471,000 | | 14,100,637,170 |
| Interlaced frame of 525 lines (3,094 or 3,089 clocks) | 8,933,925,000 | | 28,138,550,475 |
| Five fields of 312.5 lines with the line leaps | | 33,974,997,826 | |
| Microsecond | 267,750 | 339,750 | 843,750 |
| Joybus bit, 4 microseconds | 1,071,000 | 1,359,000 | 3,375,000 |
| Host sample, 48 kHz | 5,578,125 | 7,078,125 | 17,578,125 |
| Days of play before the last edge | 797 | 628 | 253 |

An audio sample is `AI_DACRATE` + 1 video clocks and an audio bit is
`AI_BITRATE` + 1, so both are whole for every register value.

**The oscillators.** The board has two. One gives the RCP clock, and the
processor multiplies that by 3/2. The other gives the video clock. The hardware
has no ratio between them, so the ratio is a modelling choice under the rule of
ADR-0056 §2. The RCP side is kept and the video side is fitted:

| Video clock | Nominal | In this grid | Difference |
| --- | ---: | ---: | ---: |
| NTSC, subcarrier x 13.6 | 535,500,000 / 11 Hz | the same: 357/1375 of 187.5 MHz | none |
| PAL, subcarrier x 11.2 | 49,656,530 Hz | 906/3421, 49,656,533.18 Hz | +0.064 parts per million |
| MPAL, subcarrier x 13.6 | 6,953,850,000 / 143 Hz | 4500/17351, 48,628,321.13 Hz | -0.011 parts per million |

The unadjusted PAL ratio would need 931 THz and end after five hours. The
unadjusted MPAL ratio would need four times 8.7 THz and end after six days.

The nominal PAL value has a check: with the documented leap pattern, five fields
last 4,965,653 video clocks, which is exactly a tenth of a second.

This set of values is timebase revision 1. A change is a new revision and a new
behaviour epoch.

**What is still open.** The 62.5 MHz of the RCP is `doc-recalled` and rests on a
crystal of 250/17 MHz multiplied by 17/4. The development kit's constants for the
NTSC and MPAL video clocks are 0.13 and 0.12 parts per million below the nominal
values. A corrected value goes through the same rule.

**Cartridge clock.** The clock chip of a cartridge has a crystal of 32,768 Hz,
which is not on the grid. Only whole seconds are visible to software. The model
counts seconds of `ticks_per_second` and keeps no finer phase.

**Horizon.** The rule is that of ADR-0053 §2: `u64::MAX` is the sentinel, live
time ends one second before it, nothing wraps, and a step that would cross
returns an error before it commits anything.

**No existing domain fits.** The rate has to be a multiple of 187.5 MHz and of
the video clock. No rate in `top-time` is a multiple of 187.5 MHz.

### 3. Identity

1. The machine tag is `N64C`.
2. The lock file is `schemas/n64.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags start with `N6`.
4. The behaviour epoch starts at 1. The identity also carries the timebase
   revision (§2), the tie revision and the RDP cost revision (§4), the video
   standard, and whether the machine started from a PIF image or by direct boot (§6).
5. Append one video source, `SourceId::N64Vi = 32`. Its samples use
   `PixelLayout::Rgb888` (ADR-0063): the filters and the gamma of the interface
   give eight bits for each colour in both frame buffer formats.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: RDRAM with hidden bits, MI, RI, PI, SI, boot profile |
| `[1, 0, 0, 0]` | VR4300 |
| `[2, 0, 0, 0]` | RSP with its memories and SP registers |
| `[3, 0, 0, 0]` | RDP with texture memory and DP registers |
| `[4, 0, 0, 0]` | Video interface |
| `[5, 0, 0, 0]` | Audio interface and audio path |
| `[6, 0, 0, 0]` | PIF |
| `[7, 0, 0, 0]` | Cartridge slot: ROM and boot chip; its save chip is `[7, 1, 0, 0]` and its clock `[7, 2, 0, 0]` |
| `[8, p, 0, 0]` | Device in controller port p (1 to 4) |
| `[8, p, 1, 0]` | Pak in that device; a cartridge in the pak is `[8, p, 1, 1]` |
| `[9, 0, 0, 0]` | Expansion port under the console |
| `[10, 0, 0, 0]` | Memory expansion socket |

### 4. Order inside a tick

The processor, the RSP and the RDP run at the same time in the hardware and
share RDRAM. The machine orders their accesses by tick. Each access has a
position, and an access runs after everything with an earlier position.

**Ties.** When several events fall on one tick, they are applied in this order:

1. video interface
2. audio interface
3. PIF and SI
4. PI
5. RDP
6. RSP, with its DMA
7. MI, which collects the interrupt lines
8. processor

A cause comes before the unit that collects it, so an interrupt raised on a tick
is seen by an instruction that starts on that tick. The RDP comes before the
RSP: a command that the RSP submits starts at the next RCP clock at the
earliest, and a status read by the RSP sees all RDP work up to that tick.

The order lives in one function of `top-machine-n64`. It is tie revision 1, and
it is a `choice`: no document read gives the winner. A change is a new revision
and a new behaviour epoch.

**Where each unit can stop.** The host can ask for any target. The machine rounds
it up to the next processor clock in `Composition::normalize_target`, as
ADR-0060 §4 does. Each unit then keeps a continuation in its state:

| Unit | Smallest part | Saved continuation |
| --- | --- | --- |
| Processor | A part starts on a processor clock and makes at most one access outside the chip. An instruction with a cache miss is several parts: line write-back, line fill, then the instruction. | The instruction, the next part, the operands and line words read so far, a pending delay slot with its target, and the tick of the next part. |
| RSP | One instruction, or a pair that issues together. | Program counter with a pending branch, the state of the clock counter, and the tick of the next instruction. |
| SP and PI DMA | One row of up to 8 bytes. | The current addresses, the remaining length and count, and the tick of the next row. |
| RDP | One span of a primitive, or one row of a texture load. | The command words, the edge positions and attribute values at the next span, and the tick of the next span. |
| VI | One line. | The current line, the leap position, and the latched active area. |
| AI | One sample. | The current buffer position, the pending buffer, and the tick of the next sample. |
| SI and PIF | One transfer, then one Joybus byte. | The PIF memory, the channel and byte reached, and the tick of the next byte. |

*Note, 2026-12-24:* the first machine has larger parts than this table. A row
of the table is what a later machine may refine, with a new tie revision.

- A run stops before the first part at or after the target. The target is not
  rounded, because every unit keeps the tick of its next part.
- A transfer of the signal processor moves at once, at the end of its time. The
  peripheral interface moves up to 128 bytes at a time, at the end of theirs.
- A texture load is one part, with the cost of all its rows.
- A transfer of the serial interface with its joybus frame is one part. The PIF
  memory changes at the end.

A part that has started before the target is complete, and its effects carry
positions before the target. Nothing carries a position at or after it.

The RDP writes a span at the tick at which the span starts. The real chip writes
pixels while it walks the span. A program that reads a frame buffer while the RDP
is drawing in the same line can see a difference. That is a stated limit of tie
revision 1.

**RDP cost.** The tick of the next part is the tick of this part plus its cost:

| Part | RCP clocks | Source |
| --- | ---: | --- |
| Span, one-cycle mode | pixels + 1 | wiki: one clock per pixel, one dead clock per line |
| Span, two-cycle mode | 2 x pixels + 1 | wiki: two clocks per pixel; the dead clock is carried over from one-cycle mode |
| Span, fill or copy mode | 64-bit groups + 1 | wiki: 64 bits at a time; one group per clock is a `choice` for fill, and so is the dead clock for both |
| Line of a primitive above the scissor, or with no pixel | 1 | wiki for the lines above; `choice` for the others |
| Row of a texture load | 64-bit words read + 1 | `choice`, by analogy with copy mode |
| No-operation, `SyncLoad`, `SyncTile`, `SyncPipe` | 1, 25, 33, 50 | wiki |
| Any other command, for each of its words | 1 | `choice` |

- "Pixels" are those inside the scissor. A `LoadBlock` is one row, and a palette
  entry counts as one word.
- A primitive costs its words first and then its spans.
- "Wiki" is the N64brew wiki, pages *Pipeline* and *Commands* of the Reality
  Display Processor, read 2026-12-24. The reference emulator gives no numbers:
  it runs a whole list in no time.
- Waits for RDRAM are not counted, so the result is a lower bound while U-5135
  is open.

The status register follows from the same costs:

- `CMD_BUSY` is set from the start of a transfer until the last command it holds
  has ended.
- `PIPE_BUSY` is set from the start of a transfer until a `SyncFull` ends.
- `TMEM_BUSY` is set while a texture load runs.
- `SyncFull` starts when the parts before it have ended and costs its one word.
  The RDP interrupt is raised at the tick at which it ends.

The rule is one function in `top-rdp`. It is RDP cost revision 1, and the
revision is part of the identity. A change is a new revision and a new behaviour
epoch.

`top-vr4300` runs a whole instruction in one call today, and `Cpu::step` makes
all its accesses at the start. It becomes a call that runs one part before the
machine is written.

**Bigger pieces.** Play may run the same RSP and RDP for longer before it
switches between units. It uses the same models. Its switch points are part of
the behaviour identity of the Play profile (§9).

### 5. Picture

1. The rasteriser works in software and is the reference. Programs can read its
   pixels, and the video interface reads its coverage bits.
2. Its input is commands and memory behind a trait, and its output is RDRAM with
   hidden bits. It names no host type, so a host renderer can be added on top
   under a later contract, which this record does not decide. That renderer has
   to match it.
3. The video filters are part of the hardware and run in the core.
4. The canonical picture follows ADR-0063: one field for each emulated field, and
   no scaling between resolutions other than the scaling that the video
   interface does itself.

### 6. Start of the machine

These are working decisions, taken under the owner's delegation. Each is behind
one named switch, so that it can be overturned.

1. **Exact** needs the PIF ROM image of the video standard, identified by hash,
   and refuses to start without it.
2. **Direct boot** writes the state that the PIF ROM and the first boot stage
   leave, and then starts the cartridge's own boot code. Play uses it when no
   image is present. The registers and memory it writes are one table with a
   source for each row. It is a stated deviation, and the identity records it.

   *Note, 2026-12-24:* direct boot is refused for a cartridge whose boot code
   reads the copy that the boot ROM leaves of itself in RSP memory. That copy is
   part of the ROM, so it does not go into the repository. This is the boot code
   for the 6105 and 7105 chips, 43 of the known cartridge dumps or 4.5% (N64brew
   wiki, *Initial Program Load*, read 2026-12-24). The message to the player
   names the PIF image by hash and size; it comes with the machine crate. With
   the image such a cartridge starts as on the console: the
   full boot path has no such limit. A boot code that no known chip accepts is
   refused too ([U-5163](../unknowns/U-5163-n64-unknown-boot-codes.md)).
3. **MPAL** is a third row of the video standard: the video clock, the VI timing
   and the colour encoding. It has no code path of its own.

### 7. What the first machine composes

Until a PIF image is available, the first machine starts by direct boot.

- the three video standards
- the processor, the RSP at low level, and the software rasteriser
- 4 or 8 MiB of RDRAM with hidden bits
- the MI, VI, AI, PI, SI and RI registers
- a cartridge with ROM, boot chip, and one of EEPROM, SRAM or no save chip
- a standard controller in any port, with an empty pak socket
- the expansion port as an empty port
- one Exact profile
- power on, reset, run, stop, save and restore

*Note, 2026-12-24:* FlashRAM, the banked SRAM, the Controller Pak and the Rumble
Pak are in the first machine too. The reset button needs the full boot path: the
processor starts again in the boot ROM, which a direct boot does not have.

### 8. Out of scope

Each of these is a later ticket or a checklist line of the epic:

- the 64DD, which is a separate crate that plugs into the expansion port; no
  ticket before it may close that port
- the Transfer Pak, paks with banks, and the cartridge clock
- the voice unit
- a renderer on the host's graphics hardware
- replacements for microcode at function level
- recompilers for the Play profile (§9)
- the variant of the console sold in China

### 9. Play profile

*Added 2026-12-25 and accepted the same day by the architecture guardian under
the owner's delegation, read whole at `78c8069fb`. Nothing of it is
implemented.*

Play takes the size of its steps from the family's reference emulator, ares
\[A]. It uses the same chip models as Exact and drives them differently. It is
selected at power-on. Exact stays the default and does not change: its order,
epoch, digests and states stay as they are, and it stays selectable for good.

Drawing the lines of the RDP on worker threads (ADR-0068 step 8) is not part of
this section. It gives the same bytes, so both profiles use it.

#### What changes for the guest

**T. The machine runs in turns.**

- *Exact:* the processor and the RSP alternate instruction by instruction, and
  every line of the RDP is an event of its own (§4).
- *Reference:* the processor runs alone for at most 2,048 of its clocks, less
  when the timer or the next queued event is nearer. An interrupt that can be
  taken ends the turn. Then the VI, the AI, the RSP, the RDP and the PIF catch
  up, in that order \[A1] \[A2].
- *Play:* a turn ends at the first of
  1. the next multiple of 2,048 processor clocks, counted from power-on,
  2. the next VI line, the end of a PI or SI transfer, or the timer interrupt,
  3. an access of the processor to anything but RDRAM and cartridge ROM.

  The processor runs alone inside a turn. At its end the other units run what
  fell due, each at its own tick, merged in the order of §4. For the third case
  they first run up to and including the tick of the access, and then the access
  takes effect. A program that polls a register therefore sees it change at the
  same tick as under Exact.
- *Tighter than the reference:* there, a register access does not end the turn.
- *Guest-visible difference:* an interrupt of the RSP, the RDP or the AI reaches
  the processor up to 2,048 clocks late, 22 microseconds or a third of a line.
  The RSP and the RDP read and write RDRAM at the end of the turn, so they can
  see a write that the processor made up to 2,048 clocks after them, and the
  processor can miss theirs for as long.

**R. The RSP runs in slices.**

- *Exact:* one instruction at a time. Each is timed by the pair model of
  `top-rsp`, from the registers that are still in flight.
- *Reference:* blocks of instructions with a clock count that is known for the
  block \[A3].
- *Play:* a slice runs until the end of the turn, a move to or from a
  coprocessor 0 register, or `BREAK`. The time of a straight run of
  instructions is what the pair model gives when nothing is in flight at its
  start. It is computed once for each run and kept with the decoded program.
  A straight run ends after a delay slot, before a coprocessor 0 move, at
  `BREAK`, and after 32 instructions.
- *Registers:* before a coprocessor 0 move takes effect, the RDP and the RSP's
  own transfer run up to and including its tick.
- *Guest-visible difference:* a stall that crosses from one run into the next is
  not counted, so a task ends a little early. The amount is **UNVERIFIED**. The
  pull request reports it for each scene as the difference in RSP clocks per
  task.

**C. The processor runs in blocks.**

- *Exact:* one part of an instruction at a time, with the interrupt check before
  each instruction.
- *Reference:* generated code for a block. Both caches keep their tags, and a
  line fill or a write-back costs a fixed number of clocks \[A4].
- *Play:* a block is what is left of one line of the instruction cache, at most
  eight instructions, decoded when the line is filled. A jump leaves it early,
  after its delay slot. Interrupts are taken between blocks. Code outside the
  instruction cache runs one instruction at a time.
- *Kept:* the tags and the data of both caches, the cost of every miss and
  interlock, `Count` and `Random` as an instruction reads them, and precise
  exceptions. The words come from the instruction cache as under Exact, so a
  program that forgets a `CACHE` instruction fails in the same way.
- *Why the caches stay:* the time of the misses sets the speed of the
  processor. Without it Play would draw more frames than the hardware.
- *Guest-visible difference:* an interrupt that the timer raises inside a block
  is taken up to seven instructions later.
- *Not covered:* generated machine code. It needs a decision of its own, because
  the workspace forbids `unsafe`.

#### Identity and states

- Play numbers its behaviour epochs from 1000. Exact keeps its sequence, so a
  bump of one never takes a number of the other.
- The fingerprint adds the profile, its epoch, a schedule version and the turn
  length of 2,048 clocks. A change to T, R or C is a new schedule version.
- The machine and the state layouts are the same for both. If a continuation
  does not fit, the pull request appends a layout to `schemas/n64.lock`.
  Decoded blocks and the times of runs are never saved: they are made again
  from the memories.
- States, movies and netplay sessions are refused across the profiles, in both
  directions and without touching the running machine. Every state saved before
  this profile exists is an Exact state. The save memory of cartridges and paks
  holds guest data and is shared.
- A run ends at the tick that was asked for. A cut services nothing, and neither
  does saving. `run(a); save; load; run(b)` equals `run(a + b)` bit for bit. The
  schedule already holds the tick up to which each unit has run, and the end of
  a turn follows from the time and the next events alone.
- A straight run of the RSP and a block of the processor are parts in the sense
  of §4: one that has started before the target is completed. A cut therefore
  never falls inside one, and neither does the end of a turn.
- Tracing, exclusive stops and replay need Exact at first. A Play session
  refuses them with a message that names the profile. Hardcore, Ranked and
  Verify claims are refused until the four checks pass.
- Play starts by the PIF image or by direct boot. Exact needs the image (§6).

#### Checks

Play never takes a digest of Exact as its expected value. It becomes selectable
when these pass, on the menu scene and the race scene of the speed rounds:

1. Two cold boots, and one run that is split and restored at uneven cuts, give
   the same video, audio and state digests.
2. The input scripts reach the same scene as under Exact, checked by looking at
   the pictures at the checkpoints.
3. The number of frame buffer swaps in 600 fields is within 2 % of Exact.
4. The sound has the same length as under Exact and no new gaps.

R has one more: the registers and memories of a task equal those of Exact when
nothing else touches them, on random programs. C has the same for blocks.

Exact counts no clocks for main memory today
([U-5103](../unknowns/U-5103-n64-vr4300-bus-timing.md)). Check 3 is worth little
before that is corrected, so the correction comes first.

*Implementation note, 2026-12-26.* Exact epoch 2 charges for RDRAM cache
fills and write-backs before the Play work begins. See
[`top-n64` board rule 6](../../crates/top-n64/src/board.rs) for the
reference costs and their limits. The hardware cost of uncached requests
and contention remains **UNVERIFIED** (U-5103). Check 3 must use a fresh
Exact run with these costs. No Play check has passed on this evidence alone.

#### Becoming the default

Play becomes the default of the desktop when the four checks pass and the 99th
percentile of the race scene is under 12.5 ms per field on the target machine,
through the real runtime with rewind on. The target machine and the 12.5 ms are
those of the performance plan. Until then the desktop offers Play as an option
of the game's settings, off by default, as it did for the 3DO.

#### Order

T with R, then C, each in its own pull request behind the same option. Each one
raises the schedule version and reports host instructions per field for both
profiles from one build, the digests of check 1 and the count of check 3.

References, read 2026-12-25 at commit `620acad1`:

- \[A] ares, `ares/n64`, <https://github.com/ares-emulator/ares/tree/620acad1fa87ad7e04abc1994621e21932693064/ares/n64>.
- \[A1] `accuracy.hpp:10` (the limit) and `cpu/cpu.cpp:163-173` (what shortens it).
- \[A2] `cpu/cpu.cpp:83-121`, the catch-up of the other units.
- \[A3] `rsp/recompiler.cpp:69-82`, deferred clocks of a block.
- \[A4] `cpu/cpu.hpp:208-221`, 48 clocks for an instruction line, and `cpu/dcache.cpp:6-20`, 40 for a data line.

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning.
- `top-n64::clock` keeps the nominal rates in hertz. The machine takes its ticks
  from §2. `MASTER_HZ` of 187.5 MHz stops being the master tick.
- Played time has a limit, as in ADR-0053: 253 days in the shortest case.
- The state is large: 8 MiB of RDRAM, 1 MiB of hidden bits, and the caches.
  The cost of a rewind point is **UNVERIFIED**.
- Speed is **UNVERIFIED**. No measurement was made.

## Alternatives considered

- **Two domains, one for each oscillator.** The audio and video interfaces read
  RDRAM and raise interrupts in the same collector as the RCP, so every such
  event would convert between domains and need its own rounding.
- **187.5 MHz as the tick, with a saved remainder for the video clock.** It is
  cheap, but no line, field or sample edge is a tick. The rule in force admits a
  fitted ratio, and the error is below a tenth of a part per million.
- **One rate for the three standards.** A common multiple is far too fine for a
  64-bit edge.
- **The RDP drawing a whole primitive at once.** A large triangle lasts many
  lines of video. The video interface would show pixels that are not drawn yet.
- **Interleaving by a fixed quantum in Exact.** The result would depend on the
  quantum. Ordering by position needs no such number.

## Acceptance tests

- The clock constants give the whole numbers of the table in §2, and the PAL and
  MPAL video clocks are within 2 parts per million of the nominal values.
- Five PAL fields with the leap pattern last 4,965,653 video clocks.
- A synthetic program measures one field with `Count`, and the result agrees with
  the table on each standard.
- An interrupt raised on the tick at which an instruction starts is taken before
  that instruction.
- A permutation of the tie list is rejected by a test that names the revision.
- A test pins each row of the RDP cost table and names the cost revision. A list
  that ends in `SyncFull` raises its interrupt at the tick that the table gives.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut in a branch delay slot, between the write-back and the fill of a cache
  line, between two rows of a DMA, between two spans of a triangle, and inside a
  Joybus frame.
- Exact without a PIF image is refused.
- A machine started a few steps before the horizon returns the horizon error with
  its state unchanged.
- The rows of `schemas/n64.lock` match the layouts in the code.

## Unverified and open questions

- The machine is `crates/top-machine-n64`. It has run synthetic programs only.
- No PIF image has run on this board, and no test ROM has run at all.
- Hardware questions: [U-5103](../unknowns/U-5103-n64-vr4300-bus-timing.md), [U-5122](../unknowns/U-5122-n64-rsp-pipeline-timing.md), [U-5135](../unknowns/U-5135-n64-rdp-command-timing.md), [U-5155](../unknowns/U-5155-n64-vi-out-of-specification-values.md) and [U-5166](../unknowns/U-5166-n64-pif-timing.md).
