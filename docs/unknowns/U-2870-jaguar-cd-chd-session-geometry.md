---
system: jaguar
component: "CHD session geometry"
question: "Which writers preserve enough information to determine absolute session geometry?"
impact: medium
impact_note: "session-aware CHD admission"
---
# U-2870 — Jaguar CD session geometry across CHD writers

## Question

Which CHD writers and revisions preserve enough information in their track
metadata to recover the absolute inter-session boundaries?

## Why it matters

A reader can recover session membership while still placing the next session at
the wrong address.

## What the references say

[MAME chdman #15886](https://github.com/mamedev/mame/pull/15886) defines
`CHSE` as a session number at a track boundary. The
[pinned Virtual Jaguar reader](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdintf.c#L587-L609)
uses a pregap heuristic.

## How it could be settled

Author synthetic discs with known three-session geometry, including stored
and virtual first-track pregaps. Compare the source and CHD readback by
writer revision, checking each gap, index and lead-out address.

## Current implementation choice

Require an explicit address source when tags establish only membership.
See the [media spec](../../crates/top-content/src/disc/model.rs).
