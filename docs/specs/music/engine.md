<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Music engine

- Status: Engine v1. Piano-roll editing is part of M14-8.
- Authority: [ADR-0018](../../adr/0018-music-editor.md)

## Time and events

Use integer MD reference ticks (one MCLK period is three ticks) in the
selected NTSC or PAL clock domain. Song time zero is the song-start epoch.
The render profile supplies reset state and phases, and the ROM's start
marker maps the song epoch onto the running machine. M14-2 uses the
first Z80 $1FF0 store effect as zero (410–455 MCLK after INT across
the measured ticks). Repeat every 896,040 MCLK NTSC or 1,070,460 MCLK PAL.
Compare times without floating point or wall-clock inputs. [ADR-0002](../../adr/0002-timebase-and-scheduling.md)

| Event | Meaning |
|---|---|
| `Opn2Address { part, reg }` | Select register byte `reg` on OPN2 part 0 or 1. |
| `Opn2Data { part, value }` | Strobe the data byte on the named part. Preserve the address and data strobes separately. |
| `PsgWrite` | Strobe a byte on the Sega PSG input. |
| RF5C164 register and wave byte | Register or physical wave RAM address with one byte at its effect tick. |
| 32X PWM word | Register and twelve-bit value applied as one strobe. |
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
individual minima do not establish electrical limits. Allow the full
[rotating write interval](../../../crates/top-opn2/src/lib.rs)
before changing selection.

| Consecutive YM strobes | Supported separation in MCLK |
|---|---|
| Address → data | 405 for FM, nominal 1,380 within a field from $2A restore to next DAC byte |
| Data → next address | 1,410 plain FM, 1,440 DAC → FM, nominal 1,500 FM → $2A restore |
| Repeated data on the selected register | 4,725 for DAC. Re-select each ordinary FM register |

### SMS, Game Gear and SG-1000

Use the selected board's reference clock and VBlank period. One Z80 T-state
is 45 reference ticks. The shared [8-bit audio feed](../../../crates/top-audio/src/sms.rs)
advances through each effect edge before applying the strobe. The log adds
`GgStereo`, `Ym2413Address`, `Ym2413Data` and `FmControl` to `PsgWrite`.

PSG and melodic YM2413 voices use the common note, timing, pitch and volume
effects with a 0–15 volume range. On GG, effect `21xx` sets the current
channel's headphone route at row start. Values 0–3 select mute, right,
left and both. Rhythm notes trigger the named percussion voice at the
chip's documented drum pitch. Rhythm accepts note delay, note cut and
volume slide. The arrangement effects work across the 8-bit layouts.

The YM2413 has one patch at registers `00`–`07`. Active voices can share
identical custom bytes. The compiler points to the conflicting channel
and row when simultaneously held notes require different bytes. Once a
voice releases, a later custom patch may change the timbre of its tail.
The rhythm layout sets the chip's rhythm bit and programs the three
percussion pitch and volume pairs at song start.
`YM2413 registers` (`crates/top-ym2413/src/lib.rs`)

### Atari 2600

The TIA has two channels with the registers AUDC (waveform), AUDF (divider)
and AUDV (volume). One field is one video frame, 262 lines on NTSC and 312
on PAL. A tick writes only the registers whose value changed, in the order
AUDC, AUDF and AUDV for each channel, and silences a released note with
AUDV. Notes keep their AUDC and AUDF.

The pitch of a note comes from the AUDF whose frequency is nearest, clamped
to 0–31:

```text
frequency = (clock / 45) / (114 × (AUDF + 1) × cycle)
```

The cycle is the waveform's mean rising-edge period in shifts from
`top_tia::audio::MEAN_CYCLE` (2 for AUDC 4 and 5, 6 for C and D, 31 for 6
and A, 93 for E, a fractional mean for the polynomial and gated waveforms).
The two-shift waveforms reach only the upper octaves and the 93-shift one only
the lower ones, so a tracker note out of range sounds at the nearest
register value. AUDC 0 and B hold a level and have no pitch
([U-3130](../../unknowns/U-3130-tia-nominal-pitch.md)).

An instrument sets AUDC and the starting volume. The volume lane sets AUDV
and the `noise` lane sets AUDC on each tick, so a note can change waveform.
The common note, timing, pitch and volume effects (`0`–`4`, `A`, `9`, `B`,
`D`, `F`, `EC` and `ED`) apply with a 0–15 volume range. The TIA has no
pan, noise-mode or chip-specific effects.

The rig is [`TiaRig`](../../../crates/top-sound-rig/src/a2600.rs). A strobe
takes effect on the first colour clock at or after its tick, and the rig
shares the board's closure and 48 kHz projection. The song time zero is the
start of the first field, after the driver's two boot scanlines.

### Atari 7800: POKEY and TIA register stream

A program for the Atari 7800 can play the POKEY of its cartridge and the
console's TIA from one stream (issue #814). The tracker traverses both
chips together, including row commands and loop detection. One tick lasts
one MARIA field. Effect `20xx` in POKEY1 writes the shared AUDCTL.

A POKEY channel plays what AUDCTL allows
([`compiler::pokey`](../../../crates/top-music/src/compiler/pokey.rs)): the
64 kHz or 15 kHz clock for every slow divider, the 1.79 MHz input clock on
channels 1 and 3, 16-bit pairs 1+2 and 3+4 that sound on the high channel,
and the high-pass of channel 1 by 3 and 2 by 4. `tuning` picks the divider
whose pure tone is nearest to the note and returns the error in 1/256
semitones, so the editor can show how far an 8-bit divider is from the
note. The periods come from the decoder in `top-pokey`. `Registers::frame`
turns the voices of one frame (pitch, distortion and volume per channel)
into the registers that change, which is the step a song compiler repeats. The gated tone and
the polynomial distortions have no nominal pitch yet. The TIA keeps the
model of the Atari 2600 target: `tia::sounding_pitch` gives the 32 pitches
of a waveform and `tia::tuning_error` the error of a note.

The stream ([`rom::a7800`](../../../crates/top-music/src/rom/a7800.rs))
holds one record per video frame with the registers that changed, runs of
idle frames, a jump for the loop and a stop. The 0BSD routine
`firmware/a7800-sound/replay.s` plays it in 67 + 29p + 28t CPU cycles for p
POKEY and t TIA writes, 496 for all fifteen registers.

The [7800 preview](../../../crates/top-sound-rig/src/a7800.rs) integrates
the TIA mono level and inverted cartridge pin level on the 48 kHz board
grid. It assumes the nominal fast CPU clock for POKEY, with the replay
routine starting at the field boundary. Host bus traffic, loop jump and
page-crossing delays and MARIA DMA can change the timing in a linked game.

### Neo Geo Pocket

The Neo Geo Pocket uses the 12,288,000 Hz scheduler grid
(`top_ngp::TICKS_PER_SECOND`) and one profile, `ngp-v1`. One driver field
is 204,968 scheduler ticks, the largest multiple of one Z80 T-state (4
ticks) inside the 204,970-tick reset raster. The six columns are Tone 1–3,
Noise, DAC L and DAC R.

Tone 1–3 and Noise drive the stereo T6W28 (`crates/top-psg/src/t6w28.rs`)
with `psg` instruments and a 0–15 volume range (`attenuation = 15 − volume`).
Effect `21xx` sets stereo routing per PSG column at row start (0 mute, 1
right, 2 left, 3 both, default 3). Tone periods follow the T6W28 rule that
a stable period `N` toggles every `N + 1` visits at 192 kHz, so
`frequency = 96_000 / (N + 1)` clamped to `0..=1023`. Effect `20xy` on
Noise sets rate `x` (0–3) and white noise `y` (0–1); rate 3 programs the
dedicated right-port noise period (selection 4) independently of Tone 3.

DAC L and DAC R drive the two 8-bit direct DAC holds (`$A3` left, `$A2`
right) using `dac` instruments and unsigned 8-bit samples. Each field
silences released DAC sides first, then interleaves active DAC sample
bytes; any field whose writes exceed the 96-write budget fails compilation
with a `PlainSlots` budget diagnostic. Board source selection (`$B8`) is
exclusive: any active DAC column
selects `$AA`, otherwise an active PSG column selects `$55`. Pitch effects
`0`–`4` apply only on the four PSG columns; arrangement, timing and volume
slide effects apply on all six columns.

The rig is [`NgpRig`](../../../crates/top-sound-rig/src/ngp.rs), wrapping
`top_psg::t6w28::T6w28` and `top_audio::ngp::NgpMixer` for the canonical
48 kHz headphone stereo projection. Per-voice stems are not part of this
cut.

### Game Boy

The Game Boy target (`target = "gb"`) uses the `16,777,216 Hz` (`2^24 Hz`)
scheduler grid (`top_sound_rig::gb::TICKS_PER_SECOND`, ADR-0025 §2) and
two profiles: `gb-dmg-v1` (`Variant::Dmg`) and `gb-cgb-v1`
(`Variant::CgbE`). One nominal VBlank driver field is `280,896` ticks
(`~59.7275 Hz`, 35,112 APU ticks). Up to 64 register writes per field land
at `FIRST_TICK = 512` and `SLOT_TICKS = 256` (exact multiples of 8 ticks).
The four columns are Pulse 1, Pulse 2, Wave and Noise, using `gb`
instruments with a 0–15 volume range.

- **Pulse 1 and Pulse 2 (`$FF10–$FF19`):** 11-bit period
  `f = 131,072 / (2048 - X) Hz`, duty `0..=3` (`NRx1[7:6]`), hardware
  envelope (`NRx2`), optional 6-bit length (`NRx1[5:0]`, `NRx4.6`), and
  CH1 hardware frequency sweep (`NR10`). Effect `20xx` (`0..=3`) or the
  `noise` macro overrides duty.
- **Wave (`$FF1A–$FF1E`, `$FF30–$FF3F`):** 11-bit period
  `f = 65,536 / (2048 - X) Hz`, 16-byte (32×4-bit nibble) Wave RAM, 2-bit
  output level (`NR32[6:5]` mapped from volume 0 / 1–4 / 5–10 / 11–15),
  and optional 8-bit length (`NR31`). Before writing changed Wave RAM
  bytes or retriggering CH3, the compiler disables `NR30` (`$00`) so
  DMG/MGB hardware never drops writes or triggers Wave RAM corruption.
- **Noise (`$FF20–$FF23`):** `NR43` clock shift `S` (`0..=13`, never
  entering frozen `14`/`15`), LFSR width (`0` = 15-bit, `1` = 7-bit) and
  divisor code `R` (`0..=7`), targeting `524,288 / (d * 2^S) ≈ 127 * f` so
  7-bit metallic mode tracks musical pitch. Effect `20xy` sets optional
  divisor override `x` (`0` = auto, `1..=7` = fixed) and width `y`
  (`0..=1`).
- **Global controls:** effect `21xx` (`0..=3`) routes each channel into
  `NR51` (bit 0 right, bit 1 left, default 3); effect `22xy` (`x, y` in
  `0..=7`) updates `NR50` master left/right volume (default `$77`).

The shared rig is [`GbRig`](../../../crates/top-sound-rig/src/gb.rs),
wrapping `top_gb_apu::Apu` on the exact `131,072 / 375` integer-rational
48 kHz grid with 512 Hz DIV-APU edges, the pinned Q24 DMG DC-blocking HPF
(`POLE = 16_715_755`), and 4-stem solo (`Pulse1`, `Pulse2`, `Wave`,
`Noise`). Both offline rendering and live desktop preview use `GbRig`.

## Desktop playback

A playback generation has an immutable EventLog, a board clock and
an exclusive reference-tick end. Include any render tail in that duration. Start, seek and generation replacement discard queued PCM
and replay from power-on up to the requested sample. A strobe at the cut
remains pending for the first audible frame. A compiled song loop replays its exact tick window at the end, preserving
chip state and sample-grid phase as in the offline renderer. A cut without
a song loop can restart with reset-and-replay. Turning looping off lets prepared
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

Hardware preview exports the selected subsong as a standalone cartridge
and feeds a headless Mega Drive's Exact-table PCM into the editor
transport. It starts at the beginning of the song. Follow uses the
compiled row schedule from the first song marker, and Stop clears the
audio queue and restores the playback origin when Follow is off. The preview keeps the
console's boot-phase chip and sample timing. Cartridge export and initial
core construction run on a background worker before the SDL stream is
locked for the swap. Exact-table emulation continues on the playback
worker. It costs more CPU than direct sound-rig rendering, and preview
can underrun on hosts that cannot sustain realtime Exact-table operation.

## Tracker time and arrangement

Each v1 musical tick follows a VBlank (approximately 59.92 Hz NTSC or
49.70 Hz PAL in the plan). Speed counts ticks per row. A groove cycles
through a list of row speeds. The UI derives BPM from the active timing.
Timer B is deferred and would be polled on MD. Its mode needs a separate
spec for poll/clear ownership, starting phase and supported tempos.
[Approved timing model](https://plans.paulo.dev/p/m14-editor-de-musicas-do-topemu-8f660133),
[MD timer wiring](../../../crates/top-opn2/src/lib.rs)

A subsong has its own orders and patterns and shares the project's chips,
instruments and samples. Each order selects one pattern ID per channel.
A pattern is a sequence of rows for that channel. A row has note,
instrument, volume and one to four hexadecimal effect columns. Reusing an
ID links all occurrences on that channel. Show that link and offer
clone-on-edit, which changes the selected order's reference to a new ID.

### Desktop tracker keys

Select a channel cell to focus the grid. Up and Down move a row, Page Up
and Page Down move a viewport, Home and End go to the ends, and Tab
moves by channel. Left and Right select fields within a pattern cell.
The physical Z and Q rows play the lower and upper octaves. Keypad
`/` and `*` change octave. Press `=` for note-off and Delete to clear
the active field. Edit enables recording and applies Step after entry.
Enter finishes a three-digit effect when its first two digits also name
a two-digit command. In the order matrix, enable Edit and type two hex
digits to assign a pattern ID.

Shift+arrows or a pointer drag selects a rectangle of channel rows.
Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste it. Ctrl+Shift+V mixes the
last copied tracker block into empty fields. Ctrl+Up and Ctrl+Down
transpose by one semitone. Add Shift for an octave. Interpolate (Ctrl+I)
fills inner rows between explicit endpoint volumes or matching plain-byte
effect arguments. Ctrl+Z and Ctrl+Shift+Z undo and redo project edits for the
session. Use Cmd for these shortcuts on macOS.

The grid auditions the selected instrument on the cursor channel. The
inspector uses the first compatible channel when the cursor channel
cannot play the selected instrument. Audition uses its own one-shot generation and applies
operator mute switches there. Edit controls whether note entry records.
With Loop enabled, Play Pattern repeats inside the selected order's cut,
using the song loop point when it falls inside that cut. Play Song and
Play from Cursor use the song's full loop window. Stop restores the
cursor position captured at Play when Follow is off.


## Effects

Playback scans channels FM1–FM6, PSG tone 1–3, PSG noise, each from
left to right. The last occurrence wins for duplicate commands in scope.
Only the last of `1`, `2`, `3` acts per channel on a row. `F` and `09`
share one global scope. Commands apply on the current row unless stated.

| Command | V1 behavior |
|---|---|
| `0xy` | Add offsets 0, x, y semitones on ticks 0, 1, 2 modulo 3. |
| `1xx`, `2xx` | Add or subtract xx units of 1/256 semitone per nonzero tick. |
| `3xx` | Set a target from the note if a voice is sounding and slide xx pitch units toward it per nonzero tick. Stop at the target. Without a sounding voice the note starts normally. |
| `4xy` | Add x to a wrapping 8-bit phase on nonzero ticks. Triangle at phase p is `2*p-128` for p < 128, otherwise `383-2*p`. Multiply by y/8 in pitch units, truncate toward zero. |
| `Axy` | Add x minus y to the base volume on nonzero ticks and clamp to the channel range. |
| `Bxx` | Jump after the row, to order xx and row zero unless combined with `D`. |
| `Dxx` | Break after the row, to row xx of the next order or of the order named by `B`. |
| `Fxx` | Set speed to xx (1–255), canceling any groove. |
| `09xx` | Select a valid groove ID and start its sequence at step zero. Use one speed per row and wrap. |
| `EDxx` | Apply the note, instrument and volume fields on tick xx. Values at or beyond the row speed skip those fields. |
| `ECxx` | Cut the voice on tick xx after row fields and slides. FM also writes TL 127 to all four operators. Values at or beyond speed have no effect. |
| `10xy` | YM global LFO enable x (0–1) and rate y (0–7) from an FM channel. Apply in channel order. |
| `11xx`, `61xx` | FM feedback and algorithm (0–7). |
| `12xx`–`15xx` | Override the four FM operator TLs (0–127, musical operator order). |
| `17xx` | FM6 only. Mode 1 selects DAC and mode 0 selects FM. A mode change stops the old voice. A new note must match the selected mode. |
| `18xx` | FM3 only. Toggle split frequency mode (0–1). With mode 1, write tracker pitch to all four frequency pairs. |
| `20xy` | PSG noise only. Set rate x (0–2 fixed, 3 uses tone-3 period) and type y (0 periodic, 1 white). |

Neo Geo CD (`ngcd`) shares common commands `0`–`4`, `A`, `B`, `D`, `F`,
`09`, `EC`, and `ED`, with channel-specific differences: FM channels 1–4
accept `10` (LFO), `11`/`61` (feedback/algorithm), `12`–`15` (operator
TLs), and `21` (pan `0`–`3`, mute/R/L/both), rejecting `17` and `18`;
SSG channels 1–3 use `20` for output mode (`0` tone, `1` noise, `2`
both, `3` mute) and `22` for shared noise period (`0`–`31`); ADPCM-A
channels 1–6 accept `21` pan (`0`–`3`) and play packed samples one-shot
at fixed hardware rate, ignoring pitch effects `0`–`4` and
`Sample::loop_bounds`.

The public manuals supply names and conventions for these TopEmu choices.
[Furnace manual, pp. 104–107, 346–347 and 372–373](https://tildearrow.org/furnace/doc/latest/manual.pdf),
[DefleMask manual, pp. 24–32 and 34](https://www.deflemask.com/manual.pdf)

Each channel remembers the last nonzero argument for each of `0`–`4`
and `A`, initially zero. A zero argument recalls its command's memory.
For `4` this applies independently to each nibble. Memory updates left
to right even when a later column wins. Continuous commands operate only
on rows containing them. A portamento target stays until a new trigger
or release. Slides, volume slide and phase advancement skip tick zero
and any tick that starts a voice. Vibrato offsets still apply on tick
zero. A new trigger resets vibrato phase.

Resolve timing and the FM6/FM3 modes first. An instrument column selects
the patch for the next trigger. Triggering loads it, keeps the base
volume when reusing the same patch, or sets the new patch's default
volume (127 for FM/DAC). Then apply the volume column. Reapply the row's
feedback, algorithm and TL effects when a delayed trigger loads an FM
patch. A cut at the same tick suppresses the onset. A cut before a delayed
note leaves the later trigger in place. Notes with no selected instrument
are errors. `OFF` releases FM and silences PSG or replaces DAC data with
midpoint samples.

## Macros and integer pitch

On a trigger, restart every instrument macro at step zero. Read a value
per active tick including the trigger tick, then advance. At the end,
jump to `loop_start` if present or hold the last value. Portamento keeps
the current lane positions. A release stops advancing the lanes.
Arp and pitch offsets add to the effect pitch. Clamp notes to C-0–B-9.
PSG volume and noise lanes replace the respective base values. The noise lane
only controls noise output. A PSG instrument shared with a tone channel still
advances that lane on the tone channel, but the lane issues no tone writes.
A direct FM TL override wins over the TL macro until the next trigger. Add
`127 - volume` to FM carrier TLs, saturating at 127. Use final algorithm
carrier assignments. FM keys follow patch, pitch and TL writes.

Pitch is signed in units of 1/256 semitone. Use A-4 at 440 Hz, integer
Q24 ratios rounded at semitone boundaries, and truncate interpolation
between boundaries. Use a Q16 frequency and round to the nearest
representable FM FNUM or PSG period, with ties up. FM block is the pitch
octave clamped to 0–7, and FNUM clamps to 0–2047. PSG period clamps to
1–1023. A fixed PSG noise rate ignores pitch. With tone-clocked noise
active, use the noise lane's final pitch for tone 3 and reject an active
independent tone 3. See the [YM pitch spec](../../../crates/top-opn2/src/lib.rs)
and [PSG clock and register behavior](../../../crates/top-psg/src/lib.rs).

DAC sample positions are Q24. For each DAC slot advance by the sample
rate times the root-relative pitch ratio times 4,725 divided by the
profile MCLK rate. Read the byte at the floor of the position, scale its
signed displacement from 128 by volume/127 toward zero, and add 128.
Wrap past a loop's end to its start with fractional overshoot. Playback
uses 128 before enable, after release, and past a nonlooping sample.
The PCM position advances on serviced slots and holds across the field
boundary. All fields in a stream that enables DAC use the DAC schedule.
The stream prepares the $2A latch at setup and logs that setup at time
zero for SoundRig. The VBlank schedule and companion limits are in the
[driver contract](topsound-driver.md).

## Piano roll

Tracker and piano roll share the cursor, playhead and project history.
Use Ctrl+Tab (Cmd+Tab on macOS, where delivered to the app) to switch.
The roll edits one channel. Ghosts show other channels in the FM or PSG
group, including the PSG noise channel. Each column represents one
tracker row. A pitch starts a half-open bar at its row and ends at the
next pitch, note-off or end of the displayed scope. The roll shows the last
`ED` argument on an onset as a tick marker. The bar still begins at the
row boundary. Playback alone resolves the effects, including jumps,
cuts and delays that fall outside the row speed.

Pattern scope shows the selected order's tracker rows, including implicit
empty rows on shorter channels. Song scope concatenates all orders in the
subsong in order-matrix order, and a bar continues across their boundaries
until the next note event. The song playhead uses the actual compiler
location. A shift-drag selects onsets inside the rectangle, across orders
in Song scope. The tracker highlights the selected onsets on its visible
order. A tracker block selects piano-roll onsets on the cursor channel
within its row range.

Gestures write the following tracker fields:

| Gesture | Tracker edits |
|---|---|
| Add | On an empty note field, write the pitch and current compatible instrument. Keep volume and effects, including any existing delay. A new onset ends the preceding bar and runs until the next event or scope end. |
| Move, duplicate | Shift selected onsets by the same integer row and semitone deltas and preserve each length. A pitch-only move changes only the pitch field. A row move carries explicit instrument, volume and all `ED` slots. A duplicate copies those fields. Preserve other effects at both locations. A move clears the carried fields at the old onset and clears its terminating `OFF`, if it has one. A duplicate preserves the source and rejects overlap with selected source bars. |
| Resize | Keep the onset and set the end to at least one row after it. Clear the old terminating `OFF` note field when the end changes. |
| Delete | Clear the onset, instrument, volume and `ED` fields of the selected notes and their terminating `OFF` note fields. Preserve all other fields. |
| Velocity | Write the row's volume field, in 00–7F for FM and 0–F for PSG. A hollow onset stem indicates an unset volume field. |

An `OFF` belongs to a bar when it is the very next note event in the
current scope. Another pitch may end a bar and always retains its fields.
A new onset ends the preceding bar at the destination. Clearing an onset
can let the preceding bar continue into the vacated rows.
A moved or copied onset needs empty note, instrument and volume fields
after clearing any moving notes. Any existing destination delay or a
nonempty effect in a carried delay's slot rejects the gesture. A bar may
end at a neighboring pitch or existing `OFF`, but may not cross either.
Reject the gesture if an empty end row has a note delay. Otherwise write
an `OFF` to that row's note field. At the exclusive scope end, the
end is implicit and no row is added. A move or duplicate beyond the
scope or pitch range is rejected. Song-scope edits can address rows in
multiple orders, including planting an `OFF` on the next order's first row.

Each successful song edit is one undo command. Resolve every affected row
through the order matrix and apply the same validation and Clone on edit /
Edit all choice as tracker edits. Edit all applies each shared row write to
every occurrence and rejects a gesture that requests different values for
the same linked row. Reject the entire gesture if any row edit fails.

## Traversal and diagnostics

Start at order zero, row zero, with reset tracker state. An advance past
the final order ends the stream. A break into a missing row of an existing
order is an error. When a row's position and complete entry state repeat,
emit its earlier field index as the loop point and end the compiled
prefix there. A one-shot stream has no loop point. The standalone MD
ROM continues at the recorded field with live chip state, like the
editor worker and the renderer. Limit each compile to 8,192 row entries, 32,768
fields and 2,000,000 strobes. The entry state includes exact DAC sample phase.
If a looping sample keeps sounding through an arrangement jump and its phase
does not repeat at a row entry within these bounds, compilation reaches a
traversal budget error. Retriggering or stopping the sample within the
arrangement loop lets the sample phase repeat.

Report resource conflicts with the subsong, order, row, tick and channel.
A budget error names the location, limiting budget and required versus
available capacity. Validate individual effect columns before traversal.
Host reserve removes whole slots from the idle-68k capacity and defaults
to zero. Reserve the last 16 DAC slots for samples without companions.

## Offline audio

See [Offline render and WAV](render.md) for the canonical PCM contract.


## Mega Drive expansions

The MD channels keep their normal Z80 schedule. The compiler appends eight
RF5C164 channels or two PWM channels. Both sample instrument types use the
sample rate at the root note and the existing Q24 pitch ratio. Their tracker
effects are note delay and cut plus the shared arrangement and tempo effects.

RF5C164 samples start on 256-byte boundaries in the 64 KiB address space.
The compiler preloads addressed bytes at tick zero while the chip is silent.
It converts unsigned source PCM to sign-magnitude and reserves 32 marker bytes
per sample to cover the largest legal fetch step. One-shot patches loop into
that marker run and become silent. A note writes the rate, start and loop
pointers, pan and envelope before enabling the channel. The compiler reports
wave-capacity and pitch-step limits at the affected subsong or row.

The 32X period is the closest supported integer divider of the SH-2 clock
to the project rate. The compiler reads source PCM with a Q24 cursor and
feeds each side independently. Offset-binary widths stay in the valid duty
range and below the signed conversion wrap. Equal widths can share the mono port.
Stereo widths are enqueued before their period edge and the shared PWM
reconstruction keeps its filter and interpolation state across writes.
