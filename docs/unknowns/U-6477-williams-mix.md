---
system: arcade
component: "Williams ADPCM analog mix"
question: "What gains and filters connect the three DAC paths to the speaker?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6477 — Williams ADPCM analog mix

## Question

What gains and filters connect the three DAC paths to the speaker?

## Why it matters

Relative music, effects and speech levels depend on the resistor network.

## What the references say

Midway MK hardware study, lines 209–238 (single-source). The study identifies the three sources without measured output levels.

## How it could be settled

Drive each DAC independently and measure the output level and impulse response.

## Current implementation choice

Center unsigned DAC codes at 128 and average normalized DAC, OKI and FM levels before stereo box integration.
