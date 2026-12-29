---
system: arcade
component: "Killer Instinct SPORT1 and DAC phase"
question: "Which serial clock, first word, circular wrap edge and analogue response reach the KI speaker?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6331 — SPORT1 and DAC phase

## Question

Which serial clock, first word, circular wrap edge and analogue response reach the KI
speaker?

## Why it matters

A one-sample slip changes buffer interrupts and can cause clicks after reset or
restore.

## What the references say

K 95–104,718–723 (single-source) identifies the mono chain. D 1960–1997,2014–2094
(single-source) batches half buffers and aligns the initial index. Those choices do
not measure the DAC pins.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Run a signed ramp and impulse from different buffer alignments and strides. Capture
SCLK, frame sync, data, wrap interrupt and analogue output. Sweep enable, reset and
divider changes mid-word.

## Current implementation choice

No driver yet. Schedule individual serial transfers from programmed registers, signal
wrap and compare native mono before resampling. Leave any unmeasured analogue filter
unspecified.
