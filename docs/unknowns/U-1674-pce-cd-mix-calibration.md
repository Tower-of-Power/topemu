---
system: pce
component: "Board audio mix"
question: "What are the normalized PSG, ADPCM and CD-DA gains and frequency responses at line/headphone outputs for each revision?"
impact: medium
impact_note: "per-model output fidelity."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1674: Model-specific normalized CD audio gain

## Question

What are the normalized PSG, ADPCM and CD-DA gains and frequency responses at line/headphone outputs for each revision?

## Why it matters

Analog resistor ratios act on different signal voltage ranges, so emulated full-scale sources need calibration for a faithful mix.

## What the references say

The IFU-30 board reconstruction gives input-node voltage coefficients and the Duo schematic gives separate integrated routing. Mesen2 and Mednafen provide only common digital levels for their CD models. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Record a fixed digital full-scale reference in each source independently on the original IFU, TurboGrafx-CD, Super add-on and Duo variants at their specified outputs, then compare gain and frequency response.

## Current implementation choice

Preserve the documented model routing and use the shared default Mednafen digital gain coefficients until calibrated measurements are available.
