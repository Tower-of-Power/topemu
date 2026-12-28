---
system: md / mcd / 32x / 32xcd
component: "Board output filter"
question: "Which filter does each Mega Drive board apply to the Mega CD and 32X audio that it mixes?"
impact: medium
impact_note: "treble of CD audio, PCM and PWM heard through the console"
filed_from: "[Output filter specification](../../crates/top-audio/src/md/filter.rs) (issue #133)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3832 — Expansion audio response through the console

## Question

What response does each board apply to expansion audio, for cartridge input, expansion port and 32X, and is the Mega CD's own RCA output flat enough to serve as the reference?

## Why it matters

The FM/PSG pole does not apply to this input, so filtering the whole mix would be wrong. Leaving it unfiltered is also bright on a console.

## What the references say

- MDFourier recordings of 2020-06-14 (`hw-measured` for the ratio). With the same Mega CD, dividing the console headphone spectrum by the Mega CD RCA spectrum during the PCM test gives one pole near 7.3 kHz on Model 1 VA3 and 7.7 kHz on a US VA6 (0.35 dB rms). For a Model 2 VA2.3 with a Mega CD 2 the ratio of the DIN output to the RCA output gives 8.8 kHz (0.15 dB rms). The FM and PSG poles of the first two boards are 3.2 and 3.4 kHz.
- The ratio is the console response only if the RCA output is flat, which nobody has shown.
- MDFourier report §5.14 (`hw-measured`): CD audio rolls off earlier on Model 2 VA1.8 than on Model 1 VA3, from about 3 kHz.
- Genesis Plus GX filters the complete mix when its optional low-pass is on (`single-source`). That contradicts the measured ratio above.

## How it could be settled

Record a CD-DA sweep and a 32X PWM sweep at the Mega CD RCA jack or 32X output and at the console jack of the same system, with the source level measured at the expansion connector.

## Current implementation choice

Expansion audio joins after the filter and stays unfiltered.
