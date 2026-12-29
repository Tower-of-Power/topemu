---
system: arcade
component: "NAOMI Gun and touch inputs"
question: "When are position and validity latched relative to the beam, poll and serial reply on each sensor path?"
impact: medium
impact_note: "Off-screen reload, calibration and moving targets"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5862 — NAOMI Gun and touch inputs

## Question

When are position and validity latched relative to the beam, poll and serial
reply on each sensor path?

## Why it matters

A sample taken one field late can turn an on-screen hit into an off-screen
reload or move a touch across a button boundary.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 1008–1013,3164–3172] distinguishes Type 2 and Gun Sense. [IO 235–245]
advertises coordinates. [T 100–143] samples a serial device periodically. None
settles the physical capture edge.

## How it could be settled

Use a timed optical stimulus and separately a touch actuator. Vary the
transition across scan lines and poll boundaries at both monitor rates.
Compare position, off-screen indication and reply delay per board.

## Current implementation choice

No NAOMI driver exists at filing. Keep beam, sensor sample and serial response
separate. Do not apply a shared one-frame correction.
