<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0046 — Virtual Boy family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/vb/plan.md), [research note](../research/vb/README.md), the specifications in `crates/top-vip/src/lib.rs`, `crates/top-vsu/src/lib.rs`, `crates/top-vb/src/lib.rs` and `crates/top-cart/src/vb.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0030](0030-pixelcode-and-source-id.md), [ADR-0031](0031-wide-timebase-and-video-spans.md), [ADR-0037](0037-pc-fx-family.md), [ADR-0045](0045-colecovision-family.md), epic #2808

## Context

The Virtual Boy has one processor of the V810 line at 20 MHz, the VIP video
chip, the VSU sound chip, 64 KiB of work RAM, a timer, a pad port, a link port
and a cartridge. It has no firmware. The parts are workspace crates with unit
tests, and `top-machine-vb` steps them on one clock. That crate has no time
domain, no saved state and no kernel output.

Three things about this machine are new to the kernel:

- it shows **two pictures**, one for each eye, and never mixes them;
- the display is **not a raster**: it lights one column of 224 LEDs at a time;
- a pixel is an **amount of light**, not a colour.

The identity below cannot change once a state file exists.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-v810` | chip | The processor. A second profile adds what this console has and the PC-FX does not (§5). |
| `top-vip` | chip | Video memory, registers, the display and drawing sequence, light per pixel. |
| `top-vsu` | chip | The six sound channels and native samples. |
| `top-cart::vb` | chip | The game pak: header, ROM, battery RAM. |
| `top-vb` | family | Kernel-free board units: decode, work RAM, timer, pad, link, wait control, interrupt levels. |
| `top-machine-vb` | machine | The assembly: wiring, scheduling, picture and sound output, state adapters, launch. It uses the public kernel API. |

The `top-systems` facade re-exports the assembly as `vb` when the machine runs.

### 2. Time

Use `DomainId::Pcfx` at 26,460,000,000 ticks per second. No new domain is added.
One processor clock is exactly **1,323 ticks**. This replaces decision D5 of the
plan, which proposed a domain of 20,000,000 ticks per second.

| Interval | Processor clocks | Ticks |
| --- | ---: | ---: |
| Processor clock | 1 | 1,323 |
| Sound chip clock, 5 MHz | 4 | 5,292 |
| Timer count, 20 µs | 400 | 529,200 |
| Timer count, 100 µs | 2,000 | 2,646,000 |
| Native sound sample, 125,000/3 Hz | 480 | 635,040 |
| Drawing block of 8 rows (U-4127) | 4,480 | 5,927,040 |
| Display frame, 20 ms (U-4120) | 400,000 | 529,200,000 |
| 48 kHz output pair | 416 2/3 | 551,250 |

The machine keeps the constants in `top-machine-vb`; `PcfxTimebase::CLOCK` and
`LINE` belong to the PC-FX and are not used. The horizon is the same, more than
22 years. `Pce` has the same rate, and `Tdo` also holds 20 MHz on a finer grid.
`Pcfx` is chosen because the two machines share a processor. A time tagged
`Pcfx` belongs to the machine that made it.

If U-4120 settles on another frame period, the constant changes and the
behaviour epoch goes up. The grid stays.

### 3. Identity

1. The machine tag is `VBOY`.
2. The lock file is `schemas/vb.lock`. The first saved layout creates it, and its
   rows are append-only.
3. Chunk tags start with `VB`. The processor keeps the shared chunk `V810`
   (`schemas/shared.lock`).
4. The behaviour epoch starts at 1.
5. Append one video source, `SourceId::VbVip`, with the next free number. Sound
   needs no source id, as in the PC-FX.
6. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: work RAM, wait control and clock |
| `[1, 0, 0, 0]` | V810 |
| `[1, 1, 0, 0]` | Registers 29 and 31 of the console's processor |
| `[2, 0, 0, 0]` | VIP with its memory |
| `[3, 0, 0, 0]` | VSU |
| `[4, 0, 0, 0]` | Cartridge slot and battery RAM |
| `[5, 0, 0, 0]` | Timer |
| `[6, 0, 0, 0]` | Pad port |
| `[7, 0, 0, 0]` | Link port |
| `[8, 0, 0, 0]` | Picture and audio path |

   *Note, 2026-12-24:* registers 29 and 31 (U-4122) belong to the console's
   profile. They have their own chunk, `VBSR`, because the PC-FX shares the
   chunk `V810`. The board has no bus receipt: at a cut no beat is open,
   because the machine answers a request in the step that makes it.

   *Note, 2026-12-24:* path `[8, 0, 0, 0]` holds the sound path in the chunk
   `VBAV`, and a memory with the columns lit so far in the open eye window. The
   behaviour epoch stays 1: no released build could write a Virtual Boy state,
   because no session or desktop entry existed. A state file of the first merge
   has no field for the sound projection, and the loader refuses it with a typed
   identity error.

### 4. Picture

1. **Pixel code.** Bits 0–13 are the time the LED is lit in this display frame,
   in units of 5 ns, 0 to 10,240. Bits 14–23 are zero, bits 24–30 are the source
   tag, and bit 31 is the blank flag and is always clear. The source is not RGB888. The red of the display and any
   other tint are presentation profiles.

   *Note, 2026-12-24:* this is the `Light` layout of
   [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md) §6. Bit 31 is
   the blank flag of `Light`. A source with no blanking inside its delivered rows
   never sets it. Here, dark is light 0 with bit 31 clear: an unlit pixel, a
   display that is off and a frame that is not shown are all code 0. No number
   changes. The code is proportional to time and 10,240 is the longest column,
   not full brightness. The brightness profile saturates near 128; it belongs to
   the session (ADR-0063 §6, U-4126).

   | Registers | Meaning | Unit |
   | --- | --- | --- |
   | `BRTA`, `BRTB`, `BRTC`, `REST` | length of each part of the pulse train, 0 to 255 | 5 ns |
   | column table entry, low byte + 1 | time of the column, 1 to 256 | 200 ns = 40 units |
   | column table entry, high byte + 1 | repeats of the train, 1 to 256 | — |

   The lit time cannot pass the time of the column, so the largest value is
   256 x 40 = 10,240 units, 51.2 µs. A pixel of level 3 reaches it when `REST` is
   zero and the repeats fill the longest column. The units and the cut at the end
   of the column are `doc-verified`: Sacred Tech Scroll, section "VIP", "Column
   Table" (200 ns) and the brightness registers (5 ns). Which parts of the train
   light each level is behaviour 4 of `crates/top-vip/src/lib.rs`
   (`single-source`).
2. **Two views.** A display frame has a left and a right view of 384 x 224.
   The core never combines them into one picture. One eye, side by side and
   anaglyph are compositions of the presentation layer.
3. **How the views travel.** This needs the shared work on views (gap K1), which
   is not decided here. The machine asks for a view index beside the position,
   with one source and one frame number for both views. The machine does not join
   the kernel before that contract exists. The plan's interim, one packed picture
   of 768 x 224, is dropped: the frame hash and recorded movies would keep the
   packed layout after the interim ends.

   *Note, 2026-12-24:* decided by the architecture guardian. The machine joins
   the kernel first without picture and sound: composition, saved state, the
   lock file and the facade. No layout on paths 0 to 7 depends on the frame
   contract. The outputs and the chunk on `[8, 0, 0, 0]` come after step 3 of
   ADR-0063. No packed picture exists in between.

   *Note, 2026-12-24:* step 3 of ADR-0063 is merged, and the machine delivers
   both views through `FrameSink::view_span`.
4. **Column order.** The chip reports a column when the display lights it. The
   adapter collects one view and delivers it as 224 rows, stamped at the end of
   that eye's window: 8 ms and 18 ms into the frame. Column times stay available
   to the debugger. If the shared work gives spans a vertical direction, the
   adapter can use it later; that changes evidence and raises the epoch.
5. **A frame that is not shown** is delivered as two dark views, so the frame
   count does not depend on the display being on.

### 5. Processor profile

The second profile is a property fixed at construction. It is not in the
processor's saved layout: the machine tag already says which profile a state
uses. The layout and the behaviour digest of the PC-FX must not change; the pull
request of the profile proves it with the existing identity tests.

The profile adds CLI and SEI, the four extra instructions XB, XH, REV and MPYHW,
the identification value, and the full 16-bit payload of a byte write to the
video chip. It is gap K5 and has its own review.

### 6. Order inside a step

The processor drives the machine, one processor phase per step.

1. The interrupt lines are sampled before the phase.
2. A bus request is granted and applied at the same tick, before the clock
   moves. No wait states are charged until U-4121 is settled.

   *Note, 2026-12-24:* decided by the architecture guardian. Revision 1 of the
   timing charges no waits, as the reference emulator does. One function of
   `top-machine-vb`, `bus::wait_clocks`, takes the region and WCR and gives the
   extra clocks of every beat. The parts run for those clocks before the grant.
   A later measurement changes that function and raises the behaviour epoch.
3. A clock phase, or a phase spent halted, advances the parts by one clock in
   this order: board units, sound chip, video chip.
4. A change made by a part is seen by the processor at the next phase.
5. A state is cut between steps only.

The scheduler may advance the parts in larger steps when no part has an event in
between. The result must be the same as with single clocks. `top-vip` and
`top-vsu` already have tests that a run does not depend on how it is split.

### 7. What the first machine (M1) composes

- the processor with its console profile, both chips, all board units, and a
  cartridge with optional battery RAM
- both views and the native sound samples
- the pad, from the machine's own input structure; the link port with nothing
  connected
- one Exact profile
- power on, reset, run, stop, save and restore

*Note, 2026-12-24:* the views and the sound samples came with the second step
(§4.3). The first merge had the rest. Sound leaves the kernel at 48 kHz, after
the high-pass filter of the output stage (U-4132).

M1 is checked with programs written for this project. There is no firmware to
supply.

### 8. Out of scope

- a Play profile, unless the speed census asks for one
- a second console on the link port
- the movement of the mirror servo (U-4133) and the response of the eye
  (U-4126)
- output to a head-mounted display

## Consequences

- Two shared changes come first: views in a frame (K1) and the processor profile
  (K5). The outputs wait for the first (§4.3).
- Kernel enums: one new video source, no new time domain.
- Savestate identity: a new tag, a new lock file and new chunk tags. No existing
  family changes.
- Determinism: none. Everything the board does is a whole number of clocks.
- Speed: the picture is small and the chips are simple. The cost of the machine
  is **UNVERIFIED**.
- A `Time` tagged `Pcfx` does not say which family made it. ADR-0039 and ADR-0045
  accepted the same cost.

## Alternatives considered

- **A domain of 20,000,000 ticks per second.** It is simpler to read, but it
  changes a kernel enum although an existing grid is exact, and 48 kHz would not
  be a whole number of its ticks.
- **Two video sources, one for each eye.** Two sources read as two pictures that
  replace each other, and nothing would say that they belong together.
- **Anaglyph in the core.** It loses information and puts a choice of colour in
  screenshots and movies.
- **A two-bit pixel with a fixed palette.** It is wrong for fades, which change
  the light and not the pixel.
- **A new processor crate.** It would copy a complete core to add six
  instructions.

## Acceptance tests

- One second of machine time is 26,460,000,000 ticks, 20,000,000 clocks and 50
  display frames.
- A synthetic program draws a different picture for each eye, and each view has
  only its own picture.
- The frame hash of that program is the same however the run is split.
- The timer, video, pad and link interrupts reach their documented vectors.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut inside a drawing block, inside an eye's window, between the two halves of a
  word access, and during a pad read. The halves of a load or a store move at
  one clock; the cache dump has clocks between them.
- The PC-FX identity tests pass without a change.
- The rows of `schemas/vb.lock` match the layouts in the code.

## Unverified and open questions

- No console software has run on this machine, and nothing has been compared
  with a console.
- Hardware questions that can change behaviour:
  [U-4120](../unknowns/U-4120-vb-frame-period.md),
  [U-4121](../unknowns/U-4121-vb-v810-bus-cycles.md),
  [U-4127](../unknowns/U-4127-vb-drawing-cost.md),
  [U-4129](../unknowns/U-4129-vb-first-frame-buffer.md) and
  [U-4133](../unknowns/U-4133-vb-column-table-start.md).
