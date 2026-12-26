---
system: arcade
component: "Model 1 Raster, timers and IRQ priority"
question: "What clocks, phases and mask rules control raster and timer interrupts?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5761 — Raster, timers and IRQ priority

## Question

What clocks, phases and mask rules control raster and timer interrupts?

## Why it matters

A missed ready event can strand the sound queue. List selection also competes with
vertical blank.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 260, 803–968, 1832–1859] shows a 36 MHz crystal, models 16 MHz dots, two periodic
timers and UART ready. [D0 857–890] schedules a mid-frame request instead. Mode bits and
reset mask remain unmeasured.

## How it could be settled

Capture dot, sync, timer writes, UART ready and acknowledge together. Write periods zero,
one and two, change mode, then mask and unmask across coincident expiries.

## Current implementation choice

No driver yet. Keep the newer event model provisional and expose pending, masked and
last-acknowledged sources independently.
