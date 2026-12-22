---
system: ym2151
component: "Noise latches"
question: "How do the two noise uses sample the LFSR and reset?"
impact: medium
impact_note: "Percussion and random vibrato diverge."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1856 — YM2151 audio and LFO noise latch timing

**Question.** Which LFSR history bit or byte is latched at each audio-noise
or noise-LFO strobe? What are the seed and latch age after reset, and do
settings 30 and 31 select distinct audio-noise rates?

**Why it matters.** These details affect percussion, random vibrato and
deterministic waveform comparisons.

**Evidence.** A7800 v5.2 `src/devices/sound/ym2151.cpp:240–278,385–392,
1163–1177,1542–1573` models a variable-rate shift register for audio and
uses a temporary 256-position capture for the LFO. The capture notes
explicitly rule out a 256-position hardware repeat. MAME at 492ba87b
`3rdparty/ymfm/src/ymfm_opm.cpp:173–224` and `ymfm_opm.h:175–178`
instead clocks the LFSR continuously, samples audio on a selectable counter
and captures a history byte for the next LFO position (single-source).

**How to settle.** Capture SO across cold and warm reset for every noise
frequency. For LFO noise, capture separate AM-only and PM-only patches
with the same start sequence, repeating with two different LFO rates.

**Current choice.** Use the A7800 audio-noise model and the generative
MAME noise source for the random LFO with A7800 depth and PM conventions.
See [the OPM spec](../../crates/top-ym2151/src/lib.rs).
