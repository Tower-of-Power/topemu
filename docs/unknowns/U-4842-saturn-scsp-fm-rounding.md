---
system: saturn
component: "SCSP FM"
question: "Which FM sum bits survive scaling, when does the carry wrap, and which slot 0 phase feeds slot 31 at a loop turn?"
impact: medium
impact_note: "sounds made with frequency modulation"
filed_from: "[SCSP](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4842 — Rounding of the SCSP frequency modulation

## Question

Which low bits survive the average, and can a fractional carry move
a positive displacement past +1023 before it wraps? When slot 0 turns
at a reverse loop, which direction does slot 31 see for its second fetch?

## Why it matters

Rounding changes feedback spectra. Wrap order can select samples
2,048 positions apart.

## What the references say

Sega gives the average and maximum displacement, but its clipping
description does not identify the carry stage (official, ST-077-R2
pp. 46, 54, 66–68). The [R-08 derivation](../research/saturn/scsp.md#fm-displacement)
compares both models. Mednafen retains an odd sum through scaling and
wraps after the carry. Ymir clears the odd bit first and adds the
carry after narrowing (single-source each). Mednafen 1.32.1
(`src/ss/scsp.inc:1568–1588,1615–1617`) uses the advanced slot 0
phase with its current direction and flags the direction at a turn
as uncertain.

## How it could be settled

Feed known signed stack words into a carrier with distinct adjacent
samples. Use sums +1 and −1 at MDL Fh. Then use sum 4094 at MDL Eh
with half a sample of phase and different data at offsets ±1024.
Hold the next slot's fraction equal to the carrier's, then vary it
alone to isolate the second fetch. Repeat across slots 31 and 0 with
reverse looping.

## Current implementation choice

Keep the full signed sum until scaling and wrap each displacement
after adding its own carry. Slot 31 uses the phase already advanced
by slot 0 and the direction established at this sample's loop check.
These follow Mednafen pending a hardware measurement.
