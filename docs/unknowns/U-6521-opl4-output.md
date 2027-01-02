---
system: arcade
component: "YMF278B wave and mixer precision"
question: "How are fractional samples, loop overshoot, reserved formats, gain stages and FM resampling rounded at the three serial outputs?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6521 — YMF278B wave and mixer precision

## Question

How are fractional samples, loop overshoot, reserved formats, gain stages and FM
resampling rounded at the three serial outputs?

## Why it matters

Interpolation and attenuation errors survive even when address and timer tests agree.

## What the references say

Single-source alternatives. A:310–344,546–569 fetches an integer sample and handles
remaining formats as packed data. M:439–480,515–566 interpolates between samples and
distinguishes attenuation stages. O:1895–1936 treats the FM mix as provisional. The
second carrier of a four-operator pair leaves through the enables of its own channel in
openMSX (`YMF262.cc:1356-1395`) and through those of the first channel in ymfm
(`ymfm_fm.ipp:969-1075`). Both give one full slot the level of one full operator
(`ymfm_pcm.cpp:334-344` and `YMF262.cc:1557-1560` with `SoundDevice.cc:67-70`). In ymfm
that is a quarter of full scale. Their 3 dB steps differ: 0.707 in ymfm, 3/4 in openMSX
(`YMF262.cc:1540-1555`).

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Load synthetic impulses, ramps and short loops into a writable test fixture. Sweep pitch
through fractional boundaries, pan and mixer levels, then capture the three digital pairs
with and without simultaneous FM. Key a four-operator pair with different outputs
enabled in its two channels.

## Current implementation choice

`crates/top-ymf278b` follows M: linear interpolation, separate envelope and level stages,
loop overshoot kept once and a silent reserved format. Gain steps are 3/4 and 1/2, rounded
down for each slot, and the pins saturate after the sum. Notes 7 to 11 of the crate header
list them. Four-operator pairs follow openMSX. The FM sum is not limited before its gain
(note 18). A full slot is a quarter of full scale, divided once after the sum (note 19).
With the 3/4 step an output can be up to 6 % louder than in ymfm for each odd code. No
output is claimed to be bit-exact without a recorded oracle.
