---
system: all
component: "Movie import and export"
question: "For each community movie format, where does one of its frames begin and end relative to our field cut, and at which point of a frame do its input row, its reset and its media commands take effect?"
impact: medium
impact_note: "a converter that is one field off produces a movie that plays and desynchronises (ADR-0042 §2.14)"
filed_from: "[ADR-0042](../adr/0042-movie-container.md) §2.14 (issue #162)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3796 — Frame alignment of community movie formats

## Question

A community movie is a list of input rows, one per frame of the emulator
that recorded it. Our movie admits input at a turn boundary, which for one
machine is the family's field cut (the convention each family records in its
manifest). To convert a row into records we need, per format and per system:

1. where the recording emulator's frame boundary lies relative to our field
   cut (start of vertical blank, end of it, a fixed line);
2. whether row `n` is the input visible during frame `n` or latched at its
   end for frame `n + 1`;
3. when a reset or power command on a row takes effect inside the frame;
4. how disc changes, controller changes and lag frames are written, if at
   all;
5. what the recording starts from (a clean power-on with which memory
   contents, a save file, a savestate of that emulator) and whether a start
   of that kind can be rebuilt on our machine.

The formats in scope are FM2 (already read for the NES inside the session
crate), GMV for the Mega Drive and BK2 per system.

## Why it matters

The converters of ADR-0042 §2.14 are only useful if the converted movie
reaches the same game states as the original run. An offset of one field, or
a reset that lands a few lines early, gives a movie that loads, plays for a
while and then drifts. The replay check cannot help here: an imported movie
has no anchors of ours until it has been reproduced once.

A different power-on state (item 5) is a second, independent reason for an
imported movie to drift. It belongs to each family's power-on questions and
is only noted here.

## What the references say

- Our code: the FM2 reader maps rows to NES host events and refuses what it
  cannot reproduce (binary logs, savestate anchors, disk commands and more;
  `crates/top-session/src/nes/fm2.rs:172-205`). It places frame `k` at tick
  `k` times the full frame length of the target timing and states that
  lag-frame polling differences from the recording emulator are not
  modelled (`crates/top-session/src/nes/fm2.rs:13-17`). Confidence: as
  stated there.
- GMV and BK2: not researched. The format descriptions published by the
  tool-assisted speedrun community are the first source; the behaviour of
  the recording emulators is the second; their source may be read but not
  copied, under the clean-room rules. Confidence: none yet.

## How it could be settled

Per format and system: write the alignment in our own words, with
citations, in the header of the converter's module. Check it with a short
movie made on the recording emulator against a project test ROM that shows
the field number and the pad state it read; the converted movie must show
the same sequence on our machine. Media are named by hash and no recording
of a commercial title enters the repository.

## Current implementation choice

No converter for GMV or BK2 exists. A converter refuses a row it cannot
place exactly and never approximates (ADR-0042 §2.14).
