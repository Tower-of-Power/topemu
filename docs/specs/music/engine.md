<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Music engine

- Status: M14-0 design. Rig parity in M14-1, write schedule in M14-2,
  versioned compiler semantics in M14-3 and piano-roll editing in M14-8.
- Authority: [ADR-0018](../../adr/0018-music-editor.md)

## Time and events

Use integer MD reference ticks (one MCLK period is three ticks) in the
selected NTSC or PAL clock domain. Song time zero is the song-start epoch.
The render profile supplies reset state and phases, and the ROM's start
marker maps the song epoch onto the running machine. M14-2 uses the
first Z80 $1FF0 store effect as zero (410–455 MCLK after INT across the measured ticks). Repeat every
896,040 MCLK NTSC or 1,070,460 MCLK PAL. Compare times without floating point
or wall-clock inputs. [ADR-0002](../../adr/0002-timebase-and-scheduling.md)

| Event | Meaning |
|---|---|
| `Opn2Address { part, reg }` | Select register byte `reg` on OPN2 part 0 or 1. |
| `Opn2Data { value }`, `Opn2DataB { value }` | Strobe the data byte on part 0 or 1, respectively. Preserve the address and data strobes separately. |
| `PsgWrite` | Strobe a byte on the Sega PSG input. |
| Future word write | Carry the target and width explicitly so a PWM word can remain atomic. |
| Future addressed memory load | Carry target, destination and payload for RF5C164 or ADPCM-A; define setup and timing with the target cut. |

Sort by `(time, seq)`. The sequence breaks ties in compiler emission order.
A cut at `end` consumes events in `[start, end)`; events at `end` remain
pending. At a write edge T, advance the chips to T and emit 48 kHz grid
points strictly before T. Apply all strobes at T in sequence before the
shared front end emits a grid point at T. Preserve the profile's chip
phase and integration history at the cut. M14-1 tests this tie and
fragmented advances against the core.
[Shared MD mixer feed](../../../crates/top-audio/src/md.rs)

Place each write at its effect time on the driver schedule. An address
selection can disrupt a pending register write, so BUSY alone cannot define
a safe schedule. The compiler reserves DAC service and address re-selection
before committing a row. See the [driver contract](topsound-driver.md) and
[U-0921](../../unknowns/U-0921-topsound-z80-ym-spacing.md).

M14-2 minimum scheduled gaps, **emulated profile; hardware unqualified**.
The [fixture test](../../../crates/top-core/tests/md_sound.rs) measures
device effects during playback. Keep each measured path intact. The
individual minima do not establish electrical limits. Allow the full [rotating write interval](../md/ym2612.md#write-capture-and-busy)
before changing selection.

| Consecutive YM strobes | Supported separation in MCLK |
|---|---|
| Address → data | 405 for FM, 1,380 from $2A restore to next DAC byte |
| Data → next address | 1,410 plain FM, 1,440 DAC → FM, 1,500 FM → $2A restore |
| Repeated data on the selected register | 4,725 for DAC. Re-select each ordinary FM register |

## Desktop playback

A playback generation has an immutable EventLog, an MD clock domain and
an exclusive end on the 48 kHz sample grid. Include any render tail in
that duration. Start, seek and generation replacement discard queued PCM
and replay from power-on up to the requested sample. A strobe at the cut
remains pending for the first audible frame. Looping resets the full rig at
the end and repeats from sample zero. Turning looping off lets prepared
frames play out and ends at the next unrendered wrap boundary.

The worker owns the SoundRig and fills a bounded stereo PCM queue. L0
compares that PCM with a direct rig render. Master gain, underrun handling,
and SDL device format conversion happen downstream.

The desktop unbinds the game's stream and clears its SDL queue before
binding the editor stream on the retained default device. On return it
retires the editor stream and worker, discards game PCM queued while away,
and rebinds the game stream. SDL handles migration of the default device.
Stream setup and rebind failures during handover get one retry with a new
logical device. If entering the editor fails, the desktop attempts to
restore the game stream.

## Tracker time and arrangement

Each v1 musical tick follows a VBlank (approximately 59.92 Hz NTSC or
49.70 Hz PAL in the plan). Speed counts ticks per row. A groove cycles
through a list of row speeds. The UI derives BPM from the active timing.
Timer B is deferred and would be polled on MD. Its mode needs a separate
spec for poll/clear ownership, starting phase and supported tempos.
[Approved timing model](https://plans.paulo.dev/p/m14-editor-de-musicas-do-topemu-8f660133),
[MD timer wiring](../md/ym2612.md#channel-3-mode-and-timers)

A subsong has its own orders and patterns and shares the project's chips,
instruments and samples. Each order selects one pattern ID per channel.
A pattern is a sequence of rows for that channel. A row has note,
instrument, volume and one to four hexadecimal effect columns. Reusing an
ID links all occurrences on that channel. Show that link and offer
clone-on-edit, which changes the selected order's reference to a new ID.

## Effects and macros

The table describes the intended effect set and conventional hex spellings.
One-digit base commands can be written with a leading zero as in the
Furnace manual. M14-3 fixes the on-disk spellings, exact units, effect
memory, tick-zero behaviour, conflicting commands and precedence relative
to row fields and macros in golden EventLogs. The public manuals document
their own trackers. They supply names and conventions here.
[Furnace manual, pp. 104–107, 346–347 and 372–373](https://tildearrow.org/furnace/doc/latest/manual.pdf),
[DefleMask manual, pp. 24–32 and 34](https://www.deflemask.com/manual.pdf)

| Command | Intended operation |
|---|---|
| `0xy` | Arpeggio cycles through the base pitch, then offsets `x` and `y` in semitones. |
| `1xx`, `2xx` | Slide the current pitch up or down by a tick step. |
| `3xx` | Slide toward the row note at a tick step, stopping at the target without retriggering it. |
| `4xy` | Oscillate pitch about the current pitch. `x` controls rate and `y` depth. |
| `Axy` | Slide volume by a tick step. The nibbles give up and down amounts. |
| `Bxx` | Jump to an order after this row. |
| `Dxx` | Break to a row of the next order after this row. |
| `Fxx` | Set speed in ticks per row. |
| `09xx` | Select a saved groove. The sequence supplies successive row speeds. |
| `EDxx` | Delay the note until the specified tick within the row. |
| `ECxx` | Cut the note at the specified tick within the row. |
| `12xx`–`15xx` | Set FM total level for operators 1–4 respectively (`00`–`7F`). |
| `10xy` | Control the FM chip LFO enable and rate. |
| `11xx`, `61xx` | Set channel feedback or algorithm respectively (`00`–`07`). |
| `18xx` | Toggle FM channel 3 independent operator frequencies. |
| `17xx` | Select DAC output on FM6 or return it to FM. |
| `20xy` | Select fixed PSG noise rates or tone-3 clock with `x`, and periodic or white noise with `y`. |

Macros are instrument-owned tick sequences expanded by the compiler. FM
supports per-operator lanes as well as channel controls. PSG supports
volume, arpeggio, pitch and noise lanes. Sample instruments carry root
note and loop. M14-3 pins macro advancement, restart and loop semantics
with the base effects. SoundRig receives the resulting writes.

Report resource conflicts at the affected rows. FM6 and DAC share the
same output resource. Tone-clocked PSG noise borrows the tone-3 period,
so a separate tone-3 frequency cannot also be assigned.

## Piano roll and diagnostics

The piano roll shows row-aligned notes extending to the next note or
note-off on the channel. The volume column supplies the velocity lane.
Automation edits write effects, and tick offsets inside a row use note
delay. Moving or resizing translates to edits of the corresponding note
start and terminating note or note-off. Resolve endpoints through the
order matrix and honor the selected linked-edit or clone-on-edit action
for every affected pattern. Check neighboring notes, occupied effect
columns and order boundaries before committing the edit. Preserve
unrelated cells and effects. M14-8 fixes collision and boundary editing
details and proves equivalent headless edits through both views.

Reject a row if its writes cannot fit the measured schedule. Report the
subsong, order, row and tick, the limiting budget and required versus
available capacity. Keep the channel and effect location when applicable
so the tracker can highlight the cause. The compiler also bounds
control-flow traversal independently of a row's write budget.
