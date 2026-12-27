---
system: cdi
component: "CDIC and drive error paths"
question: "How do the IMS66490 CDIC and Mono-I drive report uncorrectable Form 1 ECC, sync loss, out-of-range reads, mode mismatches and lid-open transitions?"
impact: medium
impact_note: "disc driver retry loops, error dialogs, mode-mismatch handling and lid-open audio muting"
filed_from: "[CDIC quirk 19](../../crates/top-cdic/src/lib.rs) (issue #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4649 — CDIC and drive error paths on Mono-I

## Question

What exact register bits, interrupts, buffer updates and audio transitions does
a Mono-I player produce on four disc error paths?

1. **Uncorrectable data sectors and missing frames.** When a Mode 2 Form 1
   sector fails P/Q error correction, a data-track sector loses its 12-byte
   sync field, or a read reaches the lead-out or an unrecorded gap, does the
   CDIC clear `DBUF` bit 14, set an undocumented error bit in `DBUF`, `XBUF` or
   `DSEL`, raise `IN4`, or hold `DBUF` bit 14 high while retrying? Does it
   distinguish real-time Form 1 (`submode & 0x40`) or Form 2 EDC mismatches?
2. **Mode and coding mismatches.** When `READ_MODE_2` (`0x2A`) encounters a
   Mode 1 sector (`mode == 1`) or an unsynced audio-track frame, does the CDIC
   deliver raw bytes to `DATA_BUFFER`, skip the frame, or abort? Does a Mode 1
   sector ever split into `ADPCM_BUFFER` when bytes 20–23 happen to match
   `FORM_2 | AUDIO`?
3. **CD-DA on a data track.** When `PLAY_CDDA` (`0x28`) runs on a data track
   (Q `CONTROL` bit 2 set / Mode 1 or Mode 2 track), does the CDIC still store
   buffer words and Q and assert `XBUF` while muting the DAC, or does it stop
   playback?
4. **Lid open / disc removal during active commands.** When the tray opens
   mid-`SEEK`, mid-`READ_*`, mid-`READ_CONTENTS` or mid-`PLAY_CDDA`, does the
   drive immediately abort the CDIC command (clearing `DBUF` bit 14) and mute
   disc-sourced audio, and does an independent RAM sound map continue playing?

## Why it matters

System software and CD-RTOS disc drivers inspect `DBUF`, `XBUF`, `AUDCTL` and
SLAVE disc status to detect unreadable media, track-type mismatches and an
opened tray. Wrong status or unmuted data noise can hang a driver poll loop or
play harsh digital garbage through the stereo output.

## What the references say

The Philips *CD-i Full Functional Specification* (Green Book), chapter II
§§2.5, 4.1, 4.5.3, 4.6, 4.7 and 4.8 (`official`), defines Mode 2 Form 1
EDC/ECC, optional Form 2 EDC, real-time sectors, the legal class/form
combinations (data = Form 1, audio = Form 2), and Q `CONTROL` bit 2 for data
tracks (whose main channel must be muted on audio players per Red Book /
IEC 60908). It does not describe IMS66490 CDIC error register bits.

cdifan, *cdichips*, `ims66490cdic.md` (`single-source`), lists the register
offsets and notes that no IMS66490 datasheet is public; its register-bit
section is unwritten.

MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (`single-source`),
`src/mame/philips/cdicdic.cpp:627-1051`, checks `mode == 2` before Mode 2
filtering, delivers frames of any kind without Form 1 ECC or sync checks, has
no path for out-of-range reads or lid-open aborts, and documents no error bit
in `DBUF`, `XBUF` or `DSEL`. See also [U-4640](U-4640-cdi-cdic-register-bits.md),
[U-4645](U-4645-cdi-cdic-audio-handover.md),
[U-4646](U-4646-cdi-cdic-cdda-and-q.md),
[U-4678](U-4678-cdi-cdic-outside-the-program.md),
[U-4685](U-4685-cdi-change-of-disc.md) and
[U-4696](U-4696-cdi-subheader-copies.md).

## Current implementation choice

No undocumented status or error bit is invented:

- **Unreadable and missing sectors:** On data reads, data-track sectors missing
  the 12-byte CD-ROM sync pattern, sealed Mode 2 Form 1 sectors (classified by
  the second subheader copy, [U-4696](U-4696-cdi-subheader-copies.md), with a
  nonzero EDC/ECC field in bytes `2072..2352`) whose P/Q ECC repair
  (`top_disc::mode2::correct_form1`) fails, frames outside
  `CdMedia::contains_frame` (past lead-out or inside a density-map gap), and
  reads with no disc loaded abort an active CDIC read via `Cdic::abort_read`.
  Real-time Form 1 sectors (`submode & 0x40`) follow the same sealed-ECC rule,
  and Form 1 sectors whose entire EDC/ECC field (`2072..2352`) is all zero
  bypass P/Q repair so stripped-ECC or unsealed images are not zeroed out by
  empty parity columns. Correctable sealed Form 1 sectors are repaired in place
  and delivered; Form 2 sectors are delivered without requiring optional EDC.
  Aborting an active read clears `DBUF` bit 14 (`DBUF_READING`) and stops
  further sector requests without flipping `DBUF` bit 0, writing chip RAM,
  raising `XBUF`, or disturbing pending `XBUF`/`ABUF` flags, active RAM DMA or
  independent RAM sound maps (a driver polling only `XBUF` instead of
  `DBUF_READING` would wait until its own timeout). When the drive is already
  idle (for example after a reset-mode completion), `DBUF` bit 14 is left
  alone. On `SectorError::NoDisc`, a disc-sourced audio timer (`!map_playing &&
  audio_periods != 0`) clears immediately; on `SectorError::Unreadable`, it
  finishes its normal countdown (preserving quirk 17's busy window at end of
  disc). When disc playback is muted, the sound path stops feeding remaining
  unplayed samples of the current sector while leaving converter and resampler
  history intact to drain to silence.
- **Mode and coding mismatches:** Mode 1 sectors (`mode == 1`) delivered during
  `READ_MODE_2` never trigger Mode 2 filtering, `ADPCM_BUFFER` splitting,
  `DBUF_AUDIO` or ADPCM playback; they land intact in `DATA_BUFFER` and advance
  the frame. Unsynced audio-track frames read by data commands are delivered
  through `Cdic::deliver_unsynced` into `DATA_BUFFER` without parsing audio
  bytes as a Mode 2 header/subheader or `END_OF_FILE`. Form 1 sectors with an
  illegal `AUDIO` submode bit never route to ADPCM. Form 2 audio sectors with
  unsupported coding bytes cancel any sound map, pace the timer when defined,
  and emit no ADPCM so prior sound drains cleanly. `PLAY_CDDA` on a data track
  (`CdTrack::data`) still runs `Cdic::deliver` (delivering Q and `XBUF`,
  dropping any RAM map and pacing `AUDCTL`'s two-period busy timer) while
  muting the CD-DA audio output path so raw data bytes are never played.
- **Lid open / disc removal:** Opening the tray or removing/swapping the disc
  via `Board::set_tray` immediately invokes `Cdic::abort_read(NoDisc)` and
  mutes disc-sourced audio while preserving pending `XBUF`, chip RAM, active
  DMA and RAM sound maps. Closing the tray with a disc updates SLAVE status and
  accepts fresh commands normally.

## How to resolve

On a Mono-I player with a logic analyser on the CDIC registers, `IN4` and line
audio:

1. Read a pressed CD-R containing a single-bit damaged Form 1 sector, a
   heavily corrupted uncorrectable Form 1 sector, a real-time Form 1 sector
   with bad ECC, a Mode 1 track and a Form 2 sector with bad EDC using
   `READ_MODE_1` and `READ_MODE_2`.
2. Start `PLAY_CDDA` on a Mode 2 data track and let it cross into an audio
   track, recording `DBUF`, `XBUF`, Q words and RCA audio output.
3. Open the tray during an active `SEEK`, `READ_MODE_2`, `PLAY_CDDA` and an
   independent `AUDCTL` sound map, logging `DBUF`, `XBUF`, `ABUF`, `AUDCTL`,
   `IN4` and SLAVE channels A–D.
