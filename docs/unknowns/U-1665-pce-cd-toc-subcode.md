---
system: pce
component: "TOC and subcode"
question: "What are the true TOC widths, absolute Q bias, pregap/index rules and raw subcode IRQ/buffering on each CD controller?"
impact: medium
impact_note: "track positions and CD+G playback."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1665: TOC lengths, Q positions and raw subcode

## Question

What are the true TOC widths, absolute Q bias, pregap/index rules and raw subcode IRQ/buffering on each CD controller?

## Why it matters

TOC arithmetic drives the CD player and games. Raw symbol timing affects CD+G seeking and sync.

## What the references say

Mesen2 emits four TOC bytes for every supported mode and synthesizes unbiased Q time. Mednafen produces TOC lengths of 2/3/4, Q from disc position frames, and a 16-byte raw subcode FIFO. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Capture TOC and both subcode paths from a synthetic disc with controlled pregaps, non-default subchannel control and alternating CD+G packet bytes. Repeat before play and through a seek.

## Current implementation choice

Use primary TOC widths, synthetic Q fields and raw symbol timing per the CD contract.
