<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0018 — Music editor

- Status: accepted in the reviewed M14 plan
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

## Rejected alternatives

- A separate desktop binary would duplicate packaging across five platforms
  and duplicate audio configuration.
- A free DAW timeline would add a second editing model and break round trips
  with the tracker grid and its driver mapping.
- Z80 effect bytecode in v1 would duplicate compiler semantics. The driver
  plays a stream of scheduled writes.
