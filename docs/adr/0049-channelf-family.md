<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0049 — Fairchild Channel F family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation; read whole by the guardian at 373bf6d2f. See the [scope note](#scope-note-2026-12-26).
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/channelf/plan.md) (decisions D1 to D14), [hardware research](../research/channelf/hardware.md), [differential run](../research/channelf/oracle.md), the specifications in `crates/top-f8/src/lib.rs` and `crates/top-channelf/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0041](0041-pluggable-connections-mega-drive.md), [ADR-0045](0045-colecovision-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), [ADR-0064](0064-family-declaration.md), [ADR-0065](0065-controls-pointers-and-vibration.md), [ADR-0066](0066-content-identity-and-media-list.md), epic #2836

## Scope note, 2026-12-26

The later profiles in §2 and §9 now run. System II uses the original NTSC
grid and the SL90025 and SL31254 set. Both PAL profiles reuse the 16 MHz
`DomainId::Lynx` grid. A half-dot is 4 ticks, a processor clock is 8, a
line is 1,024 and a frame is 319,488. The same exclusive cut and event
order apply on that grid. The last row of the 312-line raster is partial.
The rates are single-source (MAME `43299ee9`, `channelf.cpp:213–287`).
[U-4080](../unknowns/U-4080-channelf-second-board-and-pal-timing.md) stays
open. The existing model byte in the state geometry distinguishes all four
profiles. No chunk, tag or first-board continuation changed.

## Context

The Channel F has a 3850 processor, two 3851 program storage units that hold
the firmware, a frame buffer of 128 × 64 cells, a tone circuit fed by the
picture's row counter, and two hand controllers. One crystal clocks all of it.
The chips and the board are in the workspace and tested, but nothing joins
them to the kernel: no composition, no saved state, no output.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths.

Two properties of this machine need a rule of their own:

- A machine cycle lasts 4 or 6 processor clocks, and only the program decides
  which. The kernel must know the tick of a cut before it runs the machine.
- The cartridge connector has no address bus. A cartridge holds its own
  address registers and follows the processor's bus commands (ROMC).

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-f8` | chip | The 3850, the 3851, the 3853 and the address registers that the memory devices share. |
| `top-cart` | library | The two image formats and the board an image asks for. |
| `top-channelf` | family | Kernel-free board units: bus walk, video, tone, ports, cartridge boards, models. |
| `top-machine-channelf` | machine | The assembly: scheduling, state adapters, construction and the firmware check by hash. It uses the public kernel API and registers itself nowhere. |

The `top-systems` facade re-exports the assembly as `channelf` when the machine
runs.

### 2. Time

Use `DomainId::Md` at 161,079,525 ticks per second, which is 45 × 3,579,545. No
domain is added.

The crystal is 315/88 MHz. The family runs it at the grid value of
3,579,545 Hz, as the ColecoVision (ADR-0045) and the Intellivision (ADR-0050)
do. The grid value is 0.127 parts per million low.

| Interval | Ticks |
| --- | ---: |
| Crystal period | 45 |
| Processor clock (Φ) | 90 |
| Short and long machine cycle | 360 and 540 |
| Line (112 Φ) | 10,080 |
| Row (4 lines) | 40,320 |
| Frame (264 lines, 29,568 Φ) | 2,661,120 |

The frame rate is 60.5307 Hz.

**The dot is not on this grid.** A dot lasts 7/8 of a processor clock, or 78.75
ticks. Nothing in the model happens at a dot: the cell write, the row counter
and the tone move at the end of a line, and a line is a whole number of ticks.
If the position of the write inside the line is measured one day (U-4082), it is
an offset in ticks from the line's start, rounded once and never accumulated.
Plan decision D4 proposed a grid of 315/22 MHz because the dot is whole there.
This section replaces it.

**The other models are a later step.** System II and the two PAL generations
have no sourced video timing (U-4080), and `Model::timing` refuses them. Their
clocks are not rounded to this grid. The ticket that adds a PAL model looks for an
existing domain first, and otherwise asks the architecture guardian for a number.

### 3. Identity

1. The machine tag is `CHNF`.
2. The lock file is `schemas/channelf.lock`. The first saved layout creates it,
   and its rows are append-only. It also holds the rows of the F8 chips, which
   no other family uses. If one ever does, its ADR decides about them.
3. Chunk tags in `schemas/channelf.lock` start with `CH`.
4. The behaviour epoch starts at 1.
5. The machine appends one video source to `SourceId` in
   `crates/top-bus/src/av.rs`, for the cell picture: `ChannelfCells = 33`, the
   number the guardian assigned. The variant and its `layout()` arm come with
   the picture.
6. Instance paths:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: bus, position in the machine cycle and in the line |
| `[1, 0, 0, 0]` | 3850 |
| `[2, 0, 0, 0]` | Firmware chips; the units are `[2, 1, 0, 0]` and `[2, 2, 0, 0]` |
| `[3, 0, 0, 0]` | Video: write sequencer, counters and the frame buffer |
| `[4, 0, 0, 0]` | Tone envelope and audio path |
| `[5, 0, 0, 0]` | Cartridge: board latches and RAM |
| `[5, n, 0, 0]` | Chip n of the cartridge, from 1, in address order; the 3853 is chip 1 |
| `[6, 0, 0, 0]` | Console buttons; the hand controllers are `[6, 1, 0, 0]` and `[6, 2, 0, 0]` |

Firmware and cartridge ROM are launch media. A state names them by hash and
does not contain them. The state also names the cartridge board, because a raw
image does not say it, and a load on another board is refused.

### 4. Order of events

One function of `top-machine-channelf` holds this order, so a later measurement
changes that function and the behaviour epoch.

**A machine cycle has its effects at its end.** The cycle that starts at tick T
with a length of L ends at E = T + L. At E the bus settles, every memory device
takes the byte and moves its registers, port latches change and port pins are
sampled. The manual says this for the ports: input data is strobed into the
accumulator, and output data into the port latch, at the end of the second
cycle of the instruction (`official`, *F8 User's Guide*). For the address
registers no program can see the difference.

**A line ends at its own tick.** At each multiple of 10,080 ticks the write
sequencer stores a pending cell with the latches of that moment, the row counter
moves and the envelope decays by one line.

**When both fall on the same tick, the line comes first.** The cell then takes
the latches from before the cycle. No source gives the order (U-4082). Today
the board runs the line ends of a cycle after its effects, with the new
latches. The machine crate changes that, and the two differ only when a cycle
changes a latch or the strobe in the cycle in which the line ends.

**Host input** admitted at a cut T is in place before the events of tick T.

**Reset** drives the processor's reset pin. It changes neither memory nor the
position in the frame (`official` for the wiring: schematic sheet 1). It takes effect at
the end of the machine cycle in progress. The manual's reset sequence then runs
like any other. The button is a level in the state, and its reset happens once,
when it goes down: a `choice`, because no source says what the processor does
while the pin is held.

### 5. Cuts

A cut is any processor clock. The machine rounds a host target up to the next
multiple of 90 ticks and runs every event with a tick lower than the target.
Events of the target's own tick wait for the next run.

A cut can fall inside a machine cycle. The state then holds the clocks that
passed since the cycle started, and nothing else: the cycle has had no effect
yet, and `F3850::request` gives the same cycle again from the saved registers.
No chip becomes resumable inside a cycle.

### 6. The cartridge connector

The connector is `top_channelf::slot::Cartridge`: what the cartridge drives for
a ROMC state, the settled byte at the end of the cycle, and the INT REQ line.
It stays inside the family. The kernel sees a cartridge as media and as state
chunks, not as a memory window, so no kernel trait changes.

A pluggable connection in the sense of ADR-0041 is not needed: the research
found no cartridge that passes the connector through to a second one.

### 7. What the first machine composes

- the first NTSC board
- the 3850, both firmware chips, video, tone and both hand controllers
- every cartridge board that `top-cart::channelf` names, and an empty slot
- one Exact profile (plan D8)
- power on, run, reset, stop, save and restore

The user supplies the firmware, identified by SHA-1: SL31253 or SL90025 for the
first chip, and SL31254 for the second. The machine crate refuses to build a
console without both. The
published hashes were not checked against an image. Until images are available,
the machine is checked with programs written for this project, which already
run the same as in the reference (`oracle.md`).

**Memory at power-on** is filled with fixed values: every cell on the background
colour, cartridge RAM with zeros. This is a `choice`: no source gives the real
contents ([U-4103](../unknowns/U-4103-channelf-power-on-memory.md)). A change of
it raises the behaviour epoch.

**Picture and sound** come next in the same milestone. The machine emits one
source of 128 cells by 264 lines with every scanline canonical (ADR-0063). The
visible window and the pixel aspect belong to the session. The sound is the
envelope gated by the tone tap, which changes only at the end of a line and when
the program writes port 5.

### 8. Desktop, controls and content

The desktop entry is a later pull request. It follows the rules below and
adds nothing on the older path.

- **Declaration** (ADR-0064). The family writes its data file,
  `crates/top-families/src/family/channelf.rs`, and its runtime file,
  `crates/top-runtime/src/family/channelf.rs`. No other list names it.
- **Controls** (ADR-0065). The session declares two devices, `channelf-hand` and
  `channelf-console`, and takes only `Device` events for them. The family adds
  no host event.
- **Content** (ADR-0066). The profile text is the system's key in the library,
  `fairchild.channelf`. A cartridge is one medium with the role `cartridge`, the
  digest of the file's bytes and the bare key. A raw image and a container of
  the same program are two titles. A start with an empty slot has no medium and
  the key `channelf-empty` (ADR-0066 §2.4, K5).
- **Firmware** (ADR-0064 §2.3). Two slots, one for each place on the board. The
  first accepts a list of images, SL31253 and SL90025. The second accepts
  SL31254.

### 9. Out of scope

- System II and the PAL models (§2)
- a replacement firmware, or a high-level one (plan D10)
- a Play profile
- the interrupt pins of the firmware chips, which the board leaves unconnected

## Consequences

- No existing family's identity changes. The kernel gains one `SourceId` value
  and nothing else. Gaps 1 and 2 of the plan need no kernel work.
- `Timing` in `top-channelf` changes its grid from 8 to 90 ticks per processor
  clock.
- `Board::step_cycle` runs the line ends of a cycle before its effects, and gains
  a form that stops at a tick.
- Determinism: none. The board has no source outside the tick grid.
- Speed: about 400,000 machine cycles a second and 15,980 lines. The cost of the
  machine is **UNVERIFIED**.

## Alternatives considered

- **A new domain at 315/22 MHz** (plan D4). The dot would be whole, but nothing
  uses it, and a new domain changes a kernel enum and four crates.
- **A cut at a machine cycle boundary.** The kernel needs the tick before the
  run, and the length of the coming cycles depends on the program.
- **Letting a cycle run past the cut.** The state would be up to 5 clocks ahead
  of its time stamp, and host input at the cut would arrive after accesses that
  carry a later tick.
- **Effects at the start of the cycle.** The manual puts them at the end, and a
  cut inside a cycle would then hold effects that have not happened.
- **The cartridge as a memory window.** The connector has no address, a cartridge
  adds I/O ports, and a 3853 has a DC1 that the console's chips lack.

## Acceptance tests

- A frame of a program that never writes is 2,661,120 ticks and 264 lines.
- The trace of the program in `oracle.md` is the same through the machine as
  through the board alone, clocks included.
- A run cut at every processor clock over several instructions gives the same
  state as an uninterrupted run. The cuts include one inside a port write, one
  inside an interrupt entry of a cartridge 3853 and one inside the reset
  sequence.
- Save, restore and run gives the same state as an uninterrupted run on every
  cartridge board.
- A cell strobed in the last cycle of a line lands on the line that §4 says.
- A launch with a missing or unknown firmware image is refused with the name of
  the chip.
- The rows of `schemas/channelf.lock` match the layouts in the code.

## Unverified and open questions

- §§1 to 7 are built and tested in `top-machine-channelf`, with the picture and the sound output. The open interval of the sound output is one more instance, `CHAU` at the path of the tone circuit. §8 is in the desktop. The start with an empty slot is a title of the library, because the firmware has two games of its own (ADR-0066 B8).
- No firmware image and no released cartridge has been run on this board.
- Hardware questions: [U-4080](../unknowns/U-4080-channelf-second-board-and-pal-timing.md), [U-4082](../unknowns/U-4082-channelf-write-sequencer-phase.md), [U-4083](../unknowns/U-4083-channelf-rows-per-frame.md), [U-4084](../unknowns/U-4084-channelf-data-bus-contention-and-float.md), [U-4100](../unknowns/U-4100-channelf-one-bit-ram-wiring.md), [U-4102](../unknowns/U-4102-channelf-tone-decay.md) and [U-4103](../unknowns/U-4103-channelf-power-on-memory.md).
