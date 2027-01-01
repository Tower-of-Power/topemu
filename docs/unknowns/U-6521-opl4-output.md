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
distinguishes attenuation stages. O:1895–1936 treats the FM mix as provisional.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Load synthetic impulses, ramps and short loops into a writable test fixture. Sweep pitch
through fractional boundaries, pan and mixer levels, then capture the three digital pairs
with and without simultaneous FM.

## Current implementation choice

No Psikyo driver yet. Keep internal precision and clocks explicit. Require a recorded
oracle before claiming bit-exact output.
