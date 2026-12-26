<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0018 — Music editor

- Status: accepted in the reviewed M14 plan; clean-room note of 2026-12-24 under D9, tracker update of 2026-12-26 under D13
- Date: 2026-12-13
- Decider: orchestrator under the owner's delegation, after review
- Inputs: [M14 epic](https://github.com/Tower-of-Power/topemu/issues/5), [approved M14 plan](https://plans.paulo.dev/p/m14-editor-de-musicas-do-topemu-8f660133), [ADR-0002](0002-timebase-and-scheduling.md)

## Context

The tracker and piano roll edit one song model. Playback uses TopEmu's
chip cores and board audio path. Mega Drive / Genesis starts with the
YM2612, Sega VDP PSG and VA3 mix profile. The later target cuts add
SMS/GG/SG-1000, Mega CD Mode 1 and 32X, then Neo Geo CD.

## Decisions

### D1 — Desktop Music window

As of 2026-12-15, the owner requested a separate editor window. Open it
from **Tools → Music** and keep the library sidebar for system selection.
Use the normal resizable SDL window with native decorations. Selecting
Music again restores and raises the existing editor. Closing the editor
keeps the main window open. The `music/` module in
`top-ui` shares the SDL3 audio device, live settings, theme and AccessKit,
and supports testing an export in the emulator. Keep the model, file format,
compiler and exporters in headless `top-music`. Put chip cores and their
audio front end behind `top-sound-rig`. The `top-music-cli` package provides
the `top-music` executable for render, export and check.

### D4 — Song → typed EventLog → SoundRig

The compiler is the single semantic authority for effects, macros and groove.
It places writes on the measured driver schedule. SoundRig applies typed
events. WAV and stems come from the rig, VGM from the logical projection,
and a cartridge or package from the driver stream.

Extract the MD mixer feed from `top-core/src/md/chips.rs` to `top-audio`.
Both hosts use the same edge advancement, FM slot counting and per-source
integration with DAC attribution, PSG FIR and interpolation, masks, gains,
rounding and clamp. Scheduling, observation and expansion delivery stay in
`top-core`. M14-1 checks 48 kHz frame parity and preserves standalone
identities. See the [engine spec](../specs/music/engine.md).

Transport jumps use reset-and-replay in v1. Live edits replace a generation
at an explicit sample cursor. Replay checkpoints cover compiler cursor and
effect memory, rig history and clock phases, and assets. Invalidate from
the earliest affected dependency. Incremental replay requires equivalence
tests first. The worker owns the rig and produces blocks for the SDL callback.

### D5 — Exactness boundaries

| Level | Comparison and acceptance |
|---|---|
| L0 — editor and render | Equal 48 kHz stereo frames before device resampling and SDL gain, for identical song, start, loops, tail and fade. Check a golden render hash and compare the worker with WAV PCM at varied block sizes. Document the stem tap and rounding. Equality applies to the canonical mix, with no sum-of-rounded-stems guarantee. |
| L1 — VGM | Round-trip the ordered logical projection: effective chip/bank/register/value operations at the data strobe and normalized sample loads. Use the integer 44,100 Hz projection and preserve order at ties. Check loops, counts, chip clocks and flags, data blocks and VGZ. Diagnose unsupported traces. Raw strobes remain available to the rig and ROM checks. |
| L2 — ROM | In headless `top-core`, align effect-time YM and PSG strobes to the driver marker and compare song-relative half-open ticks with the scheduled EventLog. Require every strobe in order and within its per-write jitter budget. Separately replay the captured timed trace through SoundRig and compare PCM from equivalent state and phase. This qualifies the constrained emulator build and, for the package, its stated host contract. Hardware claims require validation on named boards. |

Hardware preview compiles the ROM and plays it in the emulator.
See the [VGM spec](../specs/music/vgm-export.md) and
[driver contract](../specs/music/topsound-driver.md).

### D6 — Three versions

`version` identifies the file schema. `engine` identifies tracker semantics.
`render_profile` identifies clocks, chip variants, reset and phase, mix
projection and resampling. The same saved song under the same engine
produces the same EventLog. Audio follows the current cores. Record the
render profile in export metadata. Preserve engine and profile on
schema-only saves and upgrades. A semantics upgrade is explicit.
See the [format spec](../specs/music/topsong-format.md).

### D7 — Embedded runtime licence

Keep project-authored material embedded in ROMs or shipped in packages in
separate 0BSD source files with SPDX identifiers. Include the notice in
the package. This covers startup, driver, player, source, headers and
examples that ship with the export. The rest of TopEmu remains MPL-2.0.
Music and samples retain their owners' rights.

### D8 — Measure the driver schedule first

M14-2 establishes a cycle-counted, uncompressed VBlank schedule before
M14-3 freezes the compiler and v1 format. Budget RAM, bank reads, DMA and
BUSREQ waits, DAC service and YM address re-selection for NTSC and PAL.
Generate the per-tick write stream from the EventLog and reject rows that
exceed the measured budget. Show the diagnostic at the row. Consider
compression after measurement.

### D9 — M14 clean room

Use public manuals and format specifications, including public documentation
wikis. Keep tracker and driver source out of research and implementation.
Implement from TopEmu's own specs and tests. Exports contain no third-party
driver binaries. Later third-party formats carry data only. Keep authored
fixture source and digests in Git and generated ROMs in build output.
[Repository clean-room policy](../process/CLEAN-ROOM.md)

> **Note (2026-12-24).** The sentence "Keep tracker and driver source out of research and implementation" is replaced by the repository rule in the [clean-room policy](../process/CLEAN-ROOM.md): read freely, copy nothing. The rest of D9 stands unchanged.

### D10 — Atari 2600 target

As of 2026-12-18 the editor offers the Atari 2600 (issue #428). The TIA has
two channels, so the tracker has two columns and the schema gains the
`a2600` target, its NTSC and PAL profiles and a `tia` instrument (AUDC,
AUDV and macros, schema 5). The compiler turns each note into an AUDC, AUDF
and AUDV, and the pitch table comes from the TIA spec in `top-tia`. The rig
in `top-sound-rig` wraps the board's audio block and 48 kHz projection, so
the editor and the board produce one stream. There is no VGM export because
no VGM chip exists. The cartridge export is an authored 0BSD 6502 player
that writes one register per scanline, with banks up to 32 KiB. The
single-bank cartridge is qualified at L2 on the standalone core. The banked
layouts (F8, F6 and F4) are covered only by a stream-reader round trip and a
hand model of the player until a banked L2 run exists
([U-3132](../unknowns/U-3132-tia-driver-hardware.md)). The target adds no
TIA-specific code to `top-core`.

### D11 — Neo Geo Pocket target

As of 2026-12-18 the editor offers the Neo Geo Pocket family (issue #313).
One profile, `ngp-v1`, uses the 12,288,000 Hz scheduler grid. The tracker
has six columns: Tone 1–3, Noise, DAC L and DAC R. Tone and noise columns
use a `psg` instrument. Volume 15 is loudest and becomes attenuation
`15 − volume` on each enabled side (effect `21xx` selects mute, right,
left or both, defaulting to both). A note's pitch picks the 10-bit period
with the T6W28 rule that a stable period `N` toggles every `N + 1` visits
at 192 kHz, so the tone frequency is `96_000 / (N + 1)`. Noise uses the
existing `20xy` effect: the low bit selects white noise and the high nibble
selects the rate. Rate 3 writes the dedicated right-port noise period from
the note without conflicting with Tone 3.

DAC columns use a `dac` instrument. Each driver field silences any released
DAC side first, then interleaves sample bytes for active DAC columns (one
byte per whole sample period that fits in the field, at least one byte per
active side). A field whose writes exceed the 96-write budget fails
compilation with a row budget diagnostic rather than silently truncating
the sample rate. The two sources are exclusive, as on the board: a
field with an active DAC column selects `$AA`, and a field with only PSG
voices selects `$55`. A field that uses both hears the DAC.

The sound Z80 writes the T6W28 at `$4000` and `$4001`. The Z80 map has no
DAC port, so a DAC or source byte is stored at shared `$0FE0`/`$0FE1` and
a write to `$C000` raises INT5 for the main CPU to apply `$A2`, `$A3` or
`$B8`. The export is a shared-RAM image: a 16-byte header, the 0BSD notice,
the 0BSD Z80 player, then the stream, with the Z80 image ending at or before
`$0FE0`. The round trip reads that stream back and checks 48 kHz stereo PCM
parity through `NgpRig`. There is no VGM export in this cut because the
direct DACs and `$B8` source switch have no VGM commands. The rig plays the
same writes through `top-psg::t6w28` and `top-audio::ngp`. A driver field
is 204,968 scheduler ticks, the largest multiple of one Z80 T-state (4
ticks) inside the 204,970-tick reset raster. The player's wait loop is a
pad between records. It is not cycle-locked to those ticks, and this cut
does not qualify the image on the board. Per-voice stems are not part of
this cut. The target adds no Pocket-specific code to `top-core`. Schema 6.

### D12 — Game Boy APU target

As of 2026-12-20 the editor offers the Game Boy / Game Boy Color APU
(issue #802, schema 9). Two profiles — `gb-dmg-v1` (DMG silicon) and
`gb-cgb-v1` (CGB-E silicon) — run on the exact `16,777,216 Hz` (`2^24 Hz`)
Game Boy scheduler grid (ADR-0025 §2), with one nominal VBlank driver field
equal to `280,896` ticks (`~59.7275 Hz`). The tracker has four columns:
Pulse 1, Pulse 2, Wave and Noise, using the `gb` instrument kind (pulse
duty, 0–15 volume, hardware envelope pace/direction, optional hardware
length reload, CH1 sweep `NR10`, CH3 16-byte / 32×4-bit Wave RAM, CH4
15-bit/7-bit LFSR width, and `volume`/`arp`/`pitch`/`noise` macros).

The compiler translates tracker patterns into deterministic `$FF10–$FF3F`
APU register writes with pure integer pitch math (`131,072 / (2048 - X)`
for pulses, `65,536 / (2048 - X)` for wave, `524,288 / (d * 2^S)` with
`S <= 13` for noise), stereo panning (`21xx` -> `NR51`), master volume
(`22xy` -> `NR50`), and DMG/MGB-safe CH3 Wave RAM loading (`NR30 = $00`
before updating `$FF30–$FF3F` and retriggering). Offline rendering and live
desktop preview share `top_sound_rig::gb::GbRig`, wrapping `top-gb-apu` on
the canonical `131,072 / 375` integer-rational 48 kHz grid with 512 Hz
DIV-APU edges, the pinned Q24 DMG DC-blocking HPF (`POLE = 16_715_755`),
and 4-stem solo.

Standalone `.gb` export packs the stream into a 32 KiB ROM-only (`$00`) or
64–512 KiB MBC1 (`$01`, up to 31 switchable data banks) cartridge with an
authored 0BSD 77-byte VBlank-paced SM83 player, zero vendor logo bytes,
and valid `$014D` header complement and `$014E..$0150` global checksums.
VGM 1.71 export emits the `4,194,304 Hz` DMG clock at `$80` (`0x84` header)
and `0xB3` register writes. The target adds no music-editor code to
`top-core`. Schema 9.

### D13 — Atari 7800 POKEY and TIA stream

As of 2026-12-23 the engine has a chip-level target for Atari 7800 programs
(issue #814). It is not a tracker target yet: there is no `System` variant,
no `pokey` instrument kind and no schema change. What exists is the part a
program needs to play music and the part the editor will build on:

- The pitch model. `compiler::pokey::tuning` maps a note to the divider of a
  channel under an AUDCTL setting (15 kHz, 64 kHz or 1.79 MHz clock, 8-bit
  or joined 16-bit) and returns the tuning error in 1/256 semitones, to be
  shown to the user. The periods are read from the decoder in `top-pokey`.
  The TIA keeps the Atari 2600 model and gains its pitch set and error
  (`compiler::tia::sounding_pitch`, `tuning_error`).
- The export. It is a per-frame register stream and a relocatable 0BSD
  replay routine that the user's program links and calls once per frame
  (`firmware/a7800-sound`), not a standalone cartridge: a 7800 program owns
  its display list and interrupts, and music is one call in its frame. The
  routine costs 67 + 29p + 28t CPU cycles for p POKEY and t TIA writes. The
  same source assembles for the POKEY of a 5200 or an XEGS.
- The rig. `top_sound_rig::pokey::PokeyRig` replays timed register writes
  through `top-pokey` per half clock. It has no 48 kHz projection yet,
  because the cartridge and console couplings belong to their boards.

Open: the tracker target and its schema, the 48 kHz preview, a run of the
routine on the 7800 core, and the nominal pitch of the gated and polynomial
POKEY distortions, which is not known here and is not guessed.

**Update (2026-12-26).** Schema 10 adds an `a7800` tracker target with
two TIA columns and four POKEY columns sharing one traversal and loop.
The editor and renderer use the same nominal 48 kHz board projection.
The package exporter accepts this target and existing TIA songs. A
synthetic core test runs the default replay on SALLY. The nominal pitch
of gated and polynomial distortions remains unknown.

## Rejected alternatives

- A separate desktop binary would duplicate packaging across five platforms
  and duplicate audio configuration.
- A free DAW timeline would add a second editing model and break round trips
  with the tracker grid and its driver mapping.
- Z80 effect bytecode in v1 would duplicate compiler semantics. The driver
  plays a stream of scheduled writes.
