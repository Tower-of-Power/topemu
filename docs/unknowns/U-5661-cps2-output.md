---
system: arcade
component: "CPS-2 QSound output"
question: "How is DAC word select derived, and what attenuation, repeat rate and routing reach each cabinet output?"
impact: medium
impact_note: "Channel order and volume"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5661 — CPS-2 QSound output

## Question

How is DAC word select derived, and what attenuation, repeat rate and routing reach each
cabinet output?

## Why it matters

An incorrect word boundary can swap channels. Linear scaling can misrepresent the level
reported by service mode.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[Q 10–12, 48–58, 295–334] infers channel selection and omits the attenuator. [D 110–123,
1211–1249, 10891–10899, 10983–10990] supplies a software repeat interval and gain curve.
Both are single-source assumptions.

## How it could be settled

Send separate left and right test pulses. Capture serial data, clock, select, DAC and
cabinet outputs. Hold each volume switch, log contact readback and measure gain at each step
on a stack and single PCB.

## Current implementation choice

Proposed for the first driver. Keep digital pairs before gain. Use §4's provisional contact
and linear gain model on ordinary stacks. Preserve stereo and leave physical mono routing
unclaimed.
