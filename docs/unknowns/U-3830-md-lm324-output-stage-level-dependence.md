---
system: md
component: "Board output filter"
question: "How do the LM324 output stages of Model 1 VA7 and Model 2 VA0, VA1 and VA1.8 behave at high level and high frequency?"
impact: low
impact_note: "loud treble above about 6 kHz on four board presets"
filed_from: "[Output filter specification](../../crates/top-audio/src/md/filter.rs) (issue #133)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3830 — Level-dependent treble on the LM324 boards

## Question

What is the transfer of the LM324 output stages when the signal is loud and above about 6 kHz: a slew limit, crossover distortion, or both, and with which limits?

## Why it matters

The [output filter specification](../../crates/top-audio/src/md/filter.rs) gives these boards a linear filter. The real stage attenuates loud treble more than quiet treble, so the linear filter is too bright for loud high notes and cannot create the distortion products.

## What the references say

- MDFourier recordings of 2020-06-14 (`hw-measured`, our analysis, one unit per file). On VA1 and both VA1.8 units the PSG fundamental at 15 kHz is 4 to 9 dB below a third harmonic at the same frequency; on VA0 the gap is 5 dB. On the boards that fit one RC pole the two agree within 0.1 dB. As the FM note decays, its response between 5 and 10 kHz rises by up to 2.6 dB relative to the VA3 note on these boards.
- The Model 1 VA7 recording has a noise floor near −40 dBFS, so its fit is the weakest of the set (0.5 dB rms).
- Sega Service Manual 010, April 1994, lists the LM324 for the Genesis VA7 (`official`). A slew limit is our explanation, not a measurement (`single-source`).
- No inspected emulator models the effect.

## How it could be settled

On one of these boards, record a PSG or DAC sine sweep at four levels, with FM silent, and look at the op-amp output with an oscilloscope to separate slew from crossover distortion.

## Current implementation choice

None yet. The specification uses the linear response fitted below the level-dependent region and omits the distortion.
