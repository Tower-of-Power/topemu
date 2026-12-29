---
system: arcade
component: "NAOMI Clock sources"
question: "Which CPU, bus and pixel rates and phases hold on each NAOMI motherboard revision?"
impact: high
impact_note: "Timer loops, video cadence and inter-board drift"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5840 — NAOMI Clock sources

## Question

Which CPU, bus and pixel rates and phases hold on each NAOMI motherboard
revision?

## Why it matters

A small rate error accumulates across fields. It can change timer comparisons
and make two stations disagree about when a message arrived.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 43–61,117–138,1207,2990–3007] gives board markings and a 200 MHz model with
provisional display timing. [DC 50–60] derives 199.5 MHz from console
evidence. The board sources differ.

## How it could be settled

Record oscillator outputs and external bus edges against sync on 171-7772F,
171-8183E and 171-8082C. Count peripheral timer decrements over thousands of
fields at known SPG totals and both monitor settings. Separate fixed offsets
from rate drift.

## Current implementation choice

No NAOMI driver exists at filing. Use nominal 200/100/50 MHz and a 27 MHz
video input as comparison parameters. Preserve phase and revision.
