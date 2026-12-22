---
system: pce
component: "CD-DA completion"
question: "Is the programmed CD-DA end sector inclusive on each mechanism, when does the command complete, and what filtering/muting applies?"
impact: medium
impact_note: "playback loops and end interrupts."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1666: CD-DA end sector, status and playback filtering

## Question

Is the programmed CD-DA end sector inclusive on each mechanism, when does the command complete, and what filtering/muting applies?

## Why it matters

Mode 2 completion is a timing signal. Reading an extra sector can play a sample from the adjacent track or alter a loop boundary.

## What the references say

Mesen2 uses an inclusive end, delays mode 2 Good and keeps mode 1 Busy. Mednafen uses an exclusive end, issues Good immediately and raises a separate end IRQ, and handles data mute and flagged de-emphasis. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Use distinct samples at the last frame of each sector. Compare outputs, status and IRQs for $D8/$D9 modes 0..4, addresses beyond lead-out and a data/pre-emphasis transition.

## Current implementation choice

Follow Mesen2 position, mode and completion rules. The primary waveform has no track-control-based mute or de-emphasis.
