<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0048 — Odyssey² and Videopac family

- Status: Accepted, 2026-12-24
- Section 4 revised before merge on 2026-12-24 after reading the MCS-48 timing figures; accepted by the guardian.
- Section 3 extended on 2026-12-24 with picture and sound output; accepted by the guardian.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/odyssey2/plan.md), [research note](../research/odyssey2/README.md), the specifications in `crates/top-mcs48/src/lib.rs`, `crates/top-i8244/src/lib.rs` and `crates/top-odyssey2/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0038](0038-atari-7800-family.md), [ADR-0045](0045-colecovision-family.md), epic #2882

## Context

The Magnavox Odyssey², the Philips Videopac G7000 and C52, and the Brazilian
Philips Odyssey are one board: an Intel 8048 with its firmware inside, an
Intel 8244 (60 Hz) or 8245 (50 Hz) that makes picture and sound, 128 bytes of
external RAM, a keyboard and two joysticks. The three crates that hold these
parts are in the workspace. Nothing assembles them yet.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths. It also needs a
rule for the order of processor and video chip, because the firmware changes
video registers in the middle of a picture and reads the beam position.

One crystal clocks both chips. The video chip counts half dots, and an NTSC
line has an odd number of them (455).

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-mcs48` | chip | The processor, advanced one machine cycle at a time. |
| `top-i8244` | chip | Picture, collisions, beam registers and sound, advanced half a dot at a time. |
| `top-odyssey2` | family | Kernel-free board units: models and clocks, port wiring, external decode, RAM, keyboard, joysticks, cartridge boards. |
| `top-machine-odyssey2` | machine | The assembly: chip instances, wiring, scheduling, state adapters, launch. It uses the public kernel API. |

`top-sp0256` (The Voice) and `top-z80` (the chess module) join in the second
milestone, composed by the family. The `top-systems` facade re-exports the
assembly as `odyssey2` when the machine runs.

### 2. Time

Append `DomainId::Odyssey2 = 18`. Its rate depends on the model, as the rate of
`DomainId::Tdo` depends on the standard: `Odyssey2Timebase` carries the profile.

| | NTSC, Brazil | PAL | C52 |
| --- | ---: | ---: | ---: |
| Crystal, Hz | 315,000,000 / 44 | 17,734,475 | 17,812,000 |
| Ticks per crystal period | 3 | 2 | 2 |
| Ticks per second | 945,000,000 / 44 | 35,468,950 | 35,624,000 |
| 8048 oscillator | 4 | 6 | 6 |
| Machine cycle | 60 | 90 | 90 |
| Half dot | 3 | 5 | 5 |
| Line | 1,365 | 2,280 | 2,280 |
| Lines, ticks per field | 263, 358,995 | 313, 713,640 | 313, 713,640 |

Every edge of the board is a whole tick, and a machine cycle is a whole number
of half dots: 20 on NTSC and 18 on PAL. A stream or a state cut binds the model
as well as the domain tag.

No existing domain serves both standards. `SnesMaster` has the NTSC rate, but
its PAL rate puts the 8048 oscillator at 3.6 ticks. On the `Md` grid a half dot
is 22.5 ticks.

The Voice has its own 3.12 MHz crystal. Its edges are placed on this grid with
a saved rational remainder.

### 3. Identity

1. The machine tag is `ODY2`.
2. The lock file is `schemas/odyssey2.lock`. The first saved layout creates
   it, and its rows are append-only.
3. Chunk tags start with `O2`.
4. The behaviour epoch starts at 1.
5. Instance paths:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: external RAM and the tick at which the next machine cycle begins |
| `[1, 0, 0, 0]` | 8048 |
| `[2, 0, 0, 0]` | 8244 or 8245 |
| `[3, 0, 0, 0]` | Cartridge slot and its bank latch. A pass-through unit there extends the path: The Voice is `[3, 1, 0, 0]`, its processor `[3, 1, 1, 0]` and the cartridge in it `[3, 1, 2, 0]` |
| `[4, 0, 0, 0]` | Keyboard and joysticks |
| `[5, 0, 0, 0]` | Audio path |

A cut falls on the start of a machine cycle: the processor runs whole cycles,
so the machine rounds a host target up to the next one. Both cycles of an
instruction can be cut apart. (Wording of this paragraph and of the board row
corrected on 2026-12-24, with the first saved layout.)

#### Picture and sound output (added 2026-12-24)

**Source.** One value, `SourceId::I8244`, stands for the 8244 and the 8245. Its
number is the next free one when this change merges, and is recorded here
afterwards.

**Pixel word.** The source tag is in bits 24 to 30. Bits 0 to 3 are the colour
index: red, green, blue, bright. `SOURCE_BLANK` replaces the index during
blanking.

- There is one code per half dot. A sprite can be shifted right by half a dot
  (attribute bits 0 and 1), so whole dots cannot carry the picture. An NTSC
  line is also 227.5 dots long.
- The chip picks the length of a line: 455 codes with an 8244, which is the
  NTSC ratio of colour clocks to a line, and 456 with an 8245. A line is never
  padded to the other length.
- The code is what the console drives into its colour encoder. The bright bit
  includes the board's luminance line (port 1 bit 7). Aspect, cropping and
  colour values do not enter it.
- The table from index to RGB is a versioned presentation profile in the host.
  Its first version is `odyssey2-rgbi-v1`. A better measurement of the colours
  (U-4185) adds a version and changes no digest.

**Field.** A field starts at the line after the last picture line and is
delivered between two cuts. An NTSC field is not a whole number of machine
cycles, so the cut is the first cycle start at or after that point. It is inside
vertical blank: no picture line is ever divided, and at most 19 blank codes fall
on the other side of the boundary. The field that starts at power-on is marked
incomplete.

**Sound.** The chip's 4-bit level is held and averaged over each interval of the
48 kHz grid that starts at power-on (ADR-0005 §4), by the mixer that the Atari
2600 uses. The NTSC rate is a fraction, so the mixer counts forty-fourths of a
tick and no sample edge drifts. The stream is unipolar, and the host removes the
offset. A volume step is 1,024 (U-4204). No sound source tag is added.

**State.** `[5, 0, 0, 0]` saves the held level, the index of the open frame and
its partial area as chunk `O2AU`, so a cut inside a sample continues exactly.
The revision of the sound projection is part of the machine identity.

The behaviour epoch stays 1. No shipped build and no desktop path could write a
state file between the first saved layout and this change. From the first build
that lets a user start this machine, a new instance or layout is a chunk version
or an epoch.

### 4. Order inside a machine cycle

The processor drives the board, one machine cycle per step.

A machine cycle has five states of three oscillator periods. One state is 12
ticks on NTSC and 18 on PAL and the C52.

1. For each event below, the video chip first runs to the position of that
   event. The event then takes effect.
2. An external access (`MOVX`) takes effect at the end of state 2 of the
   second cycle of its instruction, where `RD` or `WR` rises: 24 ticks into the
   cycle on NTSC, 36 on PAL.
3. `INT`, T0 and T1 are sampled at the start of state 3 of every cycle.
4. A port latch changes in the state that the figure gives for its
   instruction.
5. After the processor's part, the video chip runs to the end of the cycle.

Items 2 and 3 fall on the same tick. **The strobe comes first, then the
sample:** a write or a status read that changes what the video chip drives on
`INT` or T1 is seen by the sample of the same cycle. For `INT` the figure shows
this order, since `ALE`, during which `INT` is sampled, rises after `RD` and
`WR`. For T0 and T1 the figure does not show the sample, so the order is a
choice (U-4203).

The positions belong to the processor. They are constants of `top-mcs48`,
counted in states, and the machine converts them to ticks.

Source: Intel, *MCS-48 Microcomputer User's Manual*,
1978, page 2-10 (cycle timing) and page 2-11 (instruction timing).
Confidence: `single-source (manual figure), not measured`. A changed position
changes the behaviour epoch and no layout. The epoch stays 1 here, because no
state of this family has been saved.

### 5. What the first machine (M1) composes

- the four models of `top-odyssey2::profile`, with an 8244 or 8245
- the 8048, external RAM, keyboard and both joysticks
- the cartridge boards without a processor
- one Exact profile
- power on, run, stop, save and restore

The user supplies two images, identified by hash: the 1 KiB firmware inside the
8048 and the 512-byte character ROM inside the video chip. A launch without
either is refused. Until images are available, M1 is checked with programs and
character data written for this project.

The Brazilian console is its own model with the North American timing until its
board is documented (U-4180).

### 6. Out of scope

- The Voice, the chess module, the home computer module and the Videopac+
  G7400. Each is a later ticket of the plan.
- a high-level replacement for firmware calls
- a Play profile, unless the speed census asks for one

## Consequences

- One value is appended to `DomainId`, and with it the decoders in `top-state`,
  `top-bus` and `top-host-api` and the label in `top-ui`. Existing values keep
  their meaning.
- Savestate identity: a new tag, a new lock file and new chunk tags. No
  existing family's identity changes.
- Determinism: none. The board has no source outside the tick grid.
- Speed: the video chip evaluates every half dot, 7.2 million a second. The cost
  of the machine is **UNVERIFIED**.

## Alternatives considered

- **`SnesMaster` for NTSC and another domain for PAL.** One family would then
  have two domains to save nothing but an enum value.
- **A grid of whole dots.** An NTSC line is 227.5 dots, so a line would not
  start on a tick, and the half-dot sprite shift needs the finer unit anyway.
- **One rate for both standards.** The least common grid of the two crystals is
  thousands of times finer and gains nothing, since a console has one crystal.
- **Stepping whole instructions.** A two-cycle `MOVX` could then land a cycle,
  10 dots, away from its position.

## Acceptance tests

- A state or a stream with any earlier domain tag decodes as before, and tag 18
  decodes to the new domain.
- The clock constants give whole numbers for every row of the table in §2.
- A synthetic program that polls the beam register and changes a colour gives
  the change at the same half dot on every line.
- A write or a status read that changes `INT` or T1 at the sample tick is seen by
  the sample of the same cycle.
- A synthetic program counts lines through T1 and receives one interrupt per
  field, released by a status read.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut between the two cycles of a `MOVX` and inside an interrupt entry.
- The rows of `schemas/odyssey2.lock` match the layouts in the code.
- Consecutive fields lose and double no half dot, and every one after the first
  is complete.
- The picture codes, the sound and the final state do not depend on where a run
  is cut, a cut inside a sound sample included.

## Unverified and open questions

- The machine runs programs written for this project. Its picture and sound as a
  whole have not been compared with the reference emulator.
- No original firmware has been run on this board.
- Hardware questions: [U-4180](../unknowns/U-4180-odyssey2-brazilian-board.md), [U-4181](../unknowns/U-4181-odyssey2-ntsc-cpu-clock.md), [U-4182](../unknowns/U-4182-i8244-lines-per-frame.md), [U-4185](../unknowns/U-4185-i8244-palette-values.md), [U-4191](../unknowns/U-4191-i8244-write-latency.md), [U-4203](../unknowns/U-4203-mcs48-cycle-strobe-positions.md) and [U-4204](../unknowns/U-4204-odyssey2-sound-output-level.md).
