---
system: arcade
component: "Midway Zeus — Zeus II CRT and FIFO timing"
question: "How do programmed totals, scale and FIFO thresholds change beam timing and INT0/INT2 edges?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6374 — Zeus II CRT and FIFO timing

## Question

How do programmed totals, scale and FIFO thresholds change beam timing and
INT0/INT2 edges?

## Why it matters

A fixed startup rate or completion timer can hide queue overruns and missed
display interrupts.

## What the references say

E p. 10 and G p. 4 specify medium resolution. B 1463–1478 starts at 512×400. Z
48–78,308–351,438–470,525–560 rescales counters and schedules an assumed FIFO
delay.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Capture active video, sync and both interrupt lines with 38 changes and bursts
of different sizes. Compare a 384-line hypothesis against actual active lines
and recorded totals.

## Current implementation choice

No Zeus driver yet. Track CRT and queue deadlines independently. Treat startup
geometry and 20 microseconds as comparison inputs.
