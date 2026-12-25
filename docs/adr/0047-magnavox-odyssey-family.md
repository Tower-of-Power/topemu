<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0047 — Magnavox Odyssey (1972) family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation; §9 added 2026-12-24
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/odyssey/plan.md), [hardware inventory](../research/odyssey/README.md), [card behaviour](../research/odyssey/cards.md), the specifications in `crates/top-odyssey`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0005](0005-presentation-enhancement-integrity.md) §2.1, [ADR-0031](0031-wide-timebase-and-video-spans.md), [ADR-0045](0045-colecovision-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md) §§6–7, #3092, epic #2854

## Context

The Odyssey has no processor, no memory and no sound. It is about forty
transistors: two sync oscillators, four rectangle generators, two flip-flops, a
diode gate matrix, a summer and one thyristor. A game card only links connector
pins. `top-odyssey` models each part in closed form and evaluates one scan line
at a time. `top-machine-odyssey` assembles them, but the kernel does not run the
machine yet.

The machine needs an identity that cannot change once a state file exists. It
also has two properties no other family has:

- Nothing on the board is a bus master, and `ResourceTable::exact` asserts at
  least one.
- In the free vertical profile a field is 262 lines and 2,303 ticks. Without a
  rule for the line that the field edge cuts, two correct implementations would
  give different digests for the same picture.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-odyssey` | family | Kernel-free board units: timing, spot generators, ball drive, gate matrix, crowbar, card links, controls, rifle, line levels, board runs. |
| `top-machine-odyssey` | machine | The assembly: configuration, step order, spans, state adapters, launch. It uses the public kernel API. |

The `top-systems` facade re-exports the assembly as `odyssey`.

### 2. Time

Use `DomainId::Md` at 161,079,525 ticks per second, as ADR-0045 does. The
console has no crystal: its two oscillators are RC circuits with 10 % parts and
a factory trimmer each. The rate is therefore a model choice, not a hardware
fact.

| | Ticks | Rate |
| --- | ---: | ---: |
| Line | 10,238 | 15,733.5 Hz |
| Field, locked profile | 2,682,356 (262 lines) | 60.05 Hz |
| Field, free profile | 2,684,659 (262 lines + 2,303) | 60.000 Hz |

The service manual's targets are 15,734 Hz and 60 Hz. Whether the two
oscillators lock on a real board is U-4243.

### 3. Identity

1. The machine tag is `ODY1`.
2. The lock file is `schemas/odyssey.lock`. The first saved layout creates it,
   and its rows are append-only.
3. Chunk tags start with `OD`.
4. The behaviour epoch starts at 1.
5. The launch identity holds the board run, the vertical profile, the power-on
   record and the **link set** of the card. It does not hold the card's number:
   two cards with the same links are the same machine.
6. There is no firmware and no medium with bytes.
7. Instance paths:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: beam, latches, crowbar, ball, spot generators, the line in progress |
| `[1, 0, 0, 0]` | Card slot |
| `[2, 1, 0, 0]`, `[2, 2, 0, 0]` | Player units 1 and 2 |
| `[3, 0, 0, 0]` | Console panel: SPEED and CENTER |
| `[4, 0, 0, 0]` | Accessory jack and the rifle in it |

### 4. One nominal master, no processor

1. The resource table has one master, the **line stepper**. One step is one scan
   line. It stands for no part on the board.
2. The list of processors is **empty**. The family offers no registers, no
   instruction trace and no code/data log.
3. A tool that shows processors accepts the empty list and says that the machine
   has none. It never divides by a processor cycle count.

### 5. Order inside a step

A step is evaluated once, whole, at the tick where the line starts. The
order is:

1. Host events with that tick are already applied. An event later in the line
   acts on the next line.
2. Control voltages: the player units, the panel, the wall, then the ball lags.
3. The lit segment of each spot. The crowbar hides its
   spots as the previous line left it; a held RESET hides the same spots.
4. Coincidences, then the flip-flops and the crowbar.
5. The level changes of the line: sync, background, spot.

The line's level changes stay in the state until the line has ended. A run can
stop at any tick, also inside a line, and the part at or after the stop belongs
to the next run.

**A stop never cuts a span.** The run that contains the first tick of a span
delivers it whole. Only a level change, the end of the line or a
field edge ends one. A field run in many pieces gives the same digest as a
field run in one.

### 6. The picture

One view, one source, through the span contract as ADR-0063 implements it.
There is no second path.

1. Append one video `SourceId` for the summer, at the value that is free when
   the pull request is rebased.
2. Pixels use the `Light` layout of ADR-0063 §6. The unit is the level number,
   by table: blank for sync, 1 for the background grey and 2 for a spot. The
   table from level to brightness is a versioned profile of the session, not of
   the machine, so a measurement of the grey (U-4250) changes no digest.
3. A stretch of constant level is one span with one code, and its period is its
   length in ticks.
4. `Parity` is `Progressive` and `aligned` is true in both profiles.
5. **Every row starts at the leading edge of its horizontal sync.** Span starts
   are measured from there, also in a partial row.

A field runs from one vertical edge to the next. The edge is always reached,
one field period after the last, because no software can move it.

**Locked profile.** The edge falls on a line start. A field is rows 0 to 261,
all whole, and `start_cut` is empty.

**Free profile.** The edge falls at offset φ of a line, `0 ≤ φ < 10,238`.

| Row | Content |
| --- | --- |
| 0 | The line in progress at the edge, from φ to its end. Its first span starts at φ, not at 0. |
| 1 and up | Whole lines |
| Last | The line in progress at the next edge, from 0 to the next φ |

- When φ is not 0, `start_cut` is `{ raster: 0, offset: φ, line_ticks: 10,238 }`.
  When φ is 0, row 0 is a whole line and `start_cut` is empty.
- The next φ is `(φ + 2,303) mod 10,238`. When it is 0, the last row is whole
  and the next field opens on a line start.
- A field has 263 rows when `φ ≤ 7,935` and 264 otherwise.
- The cut line appears in both fields: as the last row of one and as row 0 of
  the other. The two parts add up to 10,238 ticks and share no tick.
- A span that crosses the edge is split there. This happens only when the edge
  falls inside a horizontal sync pulse, since the vertical pulse starts at the
  edge.

**What the digest covers.** The VID2 stream has the raster number of every row
and the start, period and code of every span, in partial rows too. φ is
therefore visible in it, and the same picture at another φ has another digest.
`start_cut` is not in the stream. φ returns to the same value after 10,238
fields, about 171 seconds.

**No card.** The console has no power. Fields keep their edges and rows, and
each row, or part of one, is a single blank span. A powered console with every
spot dark differs, because it sends background grey.

This numbering replaces the one in the code today, where the cut line counts
only as the last row of the old field.

### 7. What the first machine (M1) composes

- the board of run `BlakRun2`, in either vertical profile
- one card, or none, set at launch as a link set
- both player units, the console panel and the accessory jack with or without
  the rifle
- one Exact profile
- power on, run, stop, save and restore

A board run without a characterised table is refused.

### 8. Out of scope

- the 50 Hz export board, until a schematic of it is found (U-4249)
- detuning the two trimmers, which changes the field period
- a sound output: the console has none
- a Play profile. The Exact profile costs little enough (ticket T20,
  2026-12-24): 1.79 million host instructions for a field of card 1 with its
  picture and 1.56 million without, 1.47 and 1.28 million for card 2, the same
  within 1% in the free profile and on BK12. That is about 190 µs on a Ryzen 5
  PRO 4650GE under load, 1% of a field

### 9. The session and its controls (added 2026-12-24, ticket T10)

The controls are declared through [ADR-0065](0065-controls-pointers-and-vibration.md)
and take only `Device` events. The console has no soft reset, so a session
accepts only the power switch.

| Path | Device key | Control | Kind | Hint |
| --- | --- | --- | --- | --- |
| `port(0)`, `port(1)` | `odyssey-control` | `reset` | action, bit 0, not latching | pad button 0 |
| | | `horizontal` | absolute, slot 0 | stick 0, X |
| | | `vertical` | absolute, slot 1 | stick 0, Y |
| | | `english` | absolute, slot 2 | stick 1, Y |
| `CONSOLE` | `odyssey-console` | `speed` | absolute, slot 0 | knob |
| | | `center` | absolute, slot 1 | knob |
| `port(2)` | `odyssey-rifle` | `trigger` | action, bit 0, not latching | pad button 0 |
| | | `pump` | action, bit 1, not latching | pad button 1 |
| | | `light` | absolute, slot 0, springs to 0 | light |

- Every absolute control goes from 0 to 65,535. A knob stays where it is left.
  Position 0 is the left edge, the top edge, the low end of the ENGLISH
  voltage, the fastest ball and the leftmost wall.
- These are the values that `ODPU` and `ODPN` already hold. A session reads back
  exactly what the last event pushed, before and after a saved state.
- An event acts at the present cut. The line rule of §5 applies to it.
- Power off and on keeps every knob and button where it is.
- **The rifle (ticket T13).** It is plugged in or not for a whole power cycle
  and belongs to the launch identity. Port 2 always offers it, and holds a
  device only when it is plugged in. The front end puts the light of the
  picture where the player aims in the same sample as the trigger. A shot is
  taken when the trigger goes from off to on, and the target returns when the
  pump does; light alone does nothing. A pump stroke in the same sample comes
  first. A trigger that is held over the power switch is not another shot.
  A shot counts from level 32,767 (U-4248), so the grey of the picture is not
  enough and a third of white in it is.
- **On the desktop** the twelve cards start from the library as built-in entries
  (ADR-0066 §3.1), cards 9 and 10 with the rifle. SPEED and CENTER are in the
  Console controls window (ADR-0065 §11). A player's own image of a screen
  sheet goes over the picture (ADR-0074).
- **State of the rifle.** `ODRF` version 2 adds the trigger, the pump and the
  light. A file with version 1 loads with nobody at the rifle. The epoch stays
  1, because no other machine runs differently.
- **A movie** names the rifle in `boot` as `rifle`, with the byte 1. A console
  without it has no such entry, so its row is the same as before. The state
  layout is another one, so movies of before version 2 are refused.
- **Picture, version 1.** The levels of §6 become black, `#404040` and white. The
  grey is a choice (U-4250). The picture is 640 by 240 dots at 4:3. A dot is
  13 ticks and takes the level at its centre. The first dot starts 1,360 ticks
  into the line and the first row is line 14. That holds the whole travel of the
  position knobs. None of this is machine state or part of the digest.
- **Options.** `odyssey_run` (`blak-2`, `blak-1`, `bk12`) and `odyssey_vertical`
  (`locked`, `free`), the first value being the default. Both are configuration
  and need a new start. The card is content (ADR-0066 §3.1).
- **Going back** (ticket T18). The history is the one that every native session
  uses. It keeps field edges with their pictures. A state load and the power
  switch start a new history.
- **Slots.** The session writes a plain state file. The driver puts a label and the
  last picture around it, as for every session that has no slot format of its own
  (`crates/top-session/src/state.rs`).
- **Movies** use the container of [ADR-0042](0042-movie-container.md) and nothing
  of their own. The seat has one console, `odyssey`, with the profile `exact`:

  | Part | Content |
  | --- | --- |
  | `media` | `card`, scheme 2, the digest of ADR-0066 §3.1, 64; no row for an empty slot |
  | `boot` `card_links` | the 64 bytes of the canonical links, since no player has a file of them |
  | `boot` `power` | the fill profile as one byte, then the seed as a big-endian `u64` |
  | `entries` | the two options |

  A movie therefore starts without any file. The power switch is in the log as a
  `Reset` event. It puts the time back to zero, and going back does not cross it.
- **Steps.** "Step line" evaluates one line and stops where it ends. "Step
  field" stops at the next vertical edge.

## Consequences

- One value is appended to the video `SourceId`. No `DomainId` is added.
- The desktop's debugger, profiler and performance view must accept a machine
  without processors.
- Savestate identity: a new tag, a new lock file and new chunk tags. No
  existing family's identity changes.
- Determinism: the machine is deterministic. It uses integer arithmetic, no
  wall-clock time and no randomness. The state of the flip-flops at power on
  comes from the power-on record.
- Speed: about 15,700 steps a second. The cost is **UNVERIFIED**.
- The picture depends on step 2 of ADR-0063 (`PixelLayout` and `Light`), which
  is not on `main` on this date. The composition and its state do not.

## Alternatives considered

- **A table with no master.** It relaxes an assertion that protects every other
  family, to describe one machine.
- **A new `DomainId`.** It would name a rate that no part of the console has.
- **Row 0 as the first whole line, with the cut line left in the old field.**
  The new field would then lack output that ADR-0005 §2.1 gives it: the start of
  its vertical sync.
- **A partial row measured from the vertical edge.** The spots would jump
  sideways by φ in that row, and φ would leave the digest.
- **Evaluating a line in pieces at each stop.** The latches would need a time
  inside the line, and the result could depend on where a run stopped.

## Acceptance tests

1. A locked field has rows 0 to 261, and the spans of each row add up to 10,238
   ticks.
2. The first 10,238 free fields give 263 or 264 rows as the rule says, and the
   two parts of every cut line add up to one line. The field after them starts
   at φ = 0.
3. A field run in one piece and in pieces that stop inside a line, at a line
   start and at the field edge gives the same digest, in both profiles.
4. The same still picture at two values of φ gives two digests.
5. Save, restore and run gives the same state and digest as an uninterrupted
   run, with the cut inside a line and inside a vertical sync pulse.
6. A knob event at the first tick of a line acts on that line. One tick later it
   acts on the next.
7. Without a card every span is blank. With a card and dark spots, spans of
   code 1 appear.
8. The rows of `schemas/odyssey.lock` match the layouts in the code.
9. The desktop's processor views open on this machine and say that it has none.
   Its memory window says that the machine has no memory.
10. The ends of each control's range and values between them read back as pushed,
    before and after a saved state.
11. Every kept field comes back with its state and picture. A movie with turned
    knobs, with a step back and with a power cycle replays to the same state on
    the console that its own manifest builds.

## Unverified and open questions

- §§3–6 are in code since tickets T9 and T5 (`top-machine-odyssey`), with tests.
  §9 is in `top_session::odyssey`, and the row of a movie in
  `top_runtime::launch::odyssey`.
- Nothing in the model has been compared with a real console.
- Hardware questions: [U-4241](../unknowns/U-4241-odyssey-sync-pulse-shape.md),
  [U-4243](../unknowns/U-4243-odyssey-vertical-lock.md),
  [U-4249](../unknowns/U-4249-odyssey-50hz-and-run-differences.md) and
  [U-4250](../unknowns/U-4250-odyssey-video-levels.md).
