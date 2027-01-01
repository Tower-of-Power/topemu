---
system: arcade
component: "MSM5205 accumulator overflow and 3-bit mode"
question: "Does the accumulator saturate or wrap, and how does the 3-bit mode scale its data?"
impact: medium
filed_from: "[Board research](../research/irem-m52/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6590 — MSM5205 accumulator overflow and 3-bit mode

## Question

Does the accumulator saturate or wrap, and how does the 3-bit mode scale its data?

## Why it matters

Changes loud samples, and is the one difference between the arcade and PC Engine CD decoders.

## What the references say

See the [source list](../research/irem-m52/README.md#evidence).
Reference [1] `src/devices/sound/msm5205.cpp` (single-source) saturates at −2048 and 2047 and is unsure about the 3-bit mode. The PC Engine CD decoder in `top-pce` wraps at twelve bits, following its own sources. Both name the same chip.

## How it could be settled

Feed a real chip with a run of largest positive nibbles and record the output.

## Current implementation choice

The shared decoder takes the rule as a parameter: arcade boards saturate and the PC Engine wraps. The 3-bit mode shifts the data left by one.
