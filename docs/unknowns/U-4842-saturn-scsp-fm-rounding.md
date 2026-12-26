---
system: saturn
component: "SCSP FM"
question: "Does the SCSP discard an odd FM sum before scaling, and does interpolation carry precede displacement wrap?"
impact: medium
impact_note: "sounds made with frequency modulation"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4842 — Rounding of the SCSP frequency modulation

## Question

Which low bits survive the average, and can a fractional carry move
a positive displacement past +1023 before it wraps?

## Why it matters

Rounding changes feedback spectra. Wrap order can select samples
2,048 positions apart.

## What the references say

Sega gives the average and maximum displacement, but its clipping
description does not identify the carry stage (official, ST-077-R2
pp. 46, 54, 66–68). The [R-08 derivation](../research/saturn/scsp.md#fm-displacement)
compares both models. Mednafen retains an odd sum through scaling and
wraps after the carry. Ymir clears the odd bit first and adds the
carry after narrowing (single-source each).

## How it could be settled

Feed known signed stack words into a carrier with distinct adjacent
samples. Use sums +1 and −1 at MDL Fh. Then use sum 4094 at MDL Eh
with half a sample of phase and different data at offsets ±1024.
Hold the next slot's fraction equal to the carrier's, then vary it
alone to isolate the second fetch. Repeat across slots 31 and 0 with
reverse looping.

## Current implementation choice

The slot stores MDL and the selectors. SCSP-05 has yet to apply the
displacement. Follow Mednafen for the two rounding decisions.
