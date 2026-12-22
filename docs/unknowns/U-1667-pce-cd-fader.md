---
system: pce
component: "Fader"
question: "How do $180F target selection, restart, recovery and attenuation curves vary between original and integrated CD boards?"
impact: medium
impact_note: "fade and cutscene transitions."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1667: Fader source routing and attenuation curve

## Question

How do $180F target selection, restart, recovery and attenuation curves vary between original and integrated CD boards?

## Why it matters

The same register controls loop transitions, cutscenes and CD/player volume. Analog fade thresholds affect which durations are comparable.

## What the references say

Mesen2 uses two linear rates and restarts on every write. Mednafen retains current gain on enabled-to-enabled writes. The IFU-30 circuit reconstruction documents an RC path and common bypass, with a slow fade near eight seconds at -60 dB. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Record separate CD-DA and ADPCM sine waves for all $180F low nibbles, with repeated enable and cancellation, and plot attenuation over time for each board.

## Current implementation choice

Use primary source selection, digital rate and restart semantics.
