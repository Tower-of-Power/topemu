---
system: arcade
component: "Williams ADPCM clock"
question: "How are the OKI clock divider and SS pin strapped?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6470 — Williams ADPCM clock

## Question

How are the OKI clock divider and SS pin strapped?

## Why it matters

Playback pitch and busy duration depend on these inputs.

## What the references say

Midway MK hardware study, lines 213–215 (single-source). The proposed wiring derives 1 MHz from the 8 MHz crystal with SS high.

## How it could be settled

Probe SS and compare the oscillator and DAC sample strobes.

## Current implementation choice

Drive one OKI clock per 1,200 master ticks and select divide by 132.
