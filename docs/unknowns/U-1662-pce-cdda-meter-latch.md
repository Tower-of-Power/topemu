---
system: pce
component: "CD-DA meter"
question: "Which port toggles the channel and which captures the value, how long is re-latch inhibited, and what sample magnitude is returned?"
impact: low
impact_note: "sample displays and polling."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1662: CD-DA sample meter selection and timing

## Question

Which port toggles the channel and which captures the value, how long is re-latch inhibited, and what sample magnitude is returned?

## Why it matters

CD player meters and waveform-based code can observe both the channel select bit and the sampled word.

## What the references say

Mesen2 toggles/latches signed PCM on a write to $1805, with a 700-master-clock minimum interval. Mednafen toggles on a read of $1803 and captures absolute, fader-scaled amplitudes on writes to $1805/$1806. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Use a custom track with unequal signed left/right samples. Sweep read and write orders and inter-write intervals at both CPU speeds and with the fader on.

## Current implementation choice

Use Mesen2 signed pre-fader sampling and its re-latch interval.
