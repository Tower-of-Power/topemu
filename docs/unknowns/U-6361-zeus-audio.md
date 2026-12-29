---
system: arcade
component: "Midway Zeus — DCS2 SPORT and cabinet routing"
question: "What fixes the first serial slot, wrap interrupt phase and routing to each cabinet speaker?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6361 — DCS2 SPORT and cabinet routing

## Question

What fixes the first serial slot, wrap interrupt phase and routing to each
cabinet speaker?

## Why it matters

Correct samples can still swap, lose a channel or cancel in mono.

## What the references say

D 1960–2094 batches transfers and assumes an external rate. B
1430–1435,1480–1486 swaps channels. M pp. 45,52 and I p. 5 describe mono. E p.
10 and G p. 4 specify different speaker systems.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Play alternating synthetic impulses and opposite-polarity pairs. Capture SPORT
clock, frame sync, DAC inputs and amplifier outputs at reset, wrap and mute on
each harness.

## Current implementation choice

No Zeus driver yet. Keep the two serial lanes through the sound device and
model speaker wiring per cabinet. Test external clock separately.
