---
system: arcade
component: "Midway Zeus — Grid relative inputs"
question: "How do trackball counters wrap, latch and clear relative to 49-way and keypad sampling?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6382 — Grid relative inputs

## Question

How do trackball counters wrap, latch and clear relative to 49-way and keypad
sampling?

## Why it matters

Reading an axis twice must neither lose a turn nor duplicate movement.

## What the references say

G pp. 4–7 establishes the cabinet. B 556–559,695–699,721–733,905–909,1356–1396
supplies port order but no quadrature timing.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Inject counted quadrature steps in each direction across a wrap. Alternate X/Y
read order with repeated reads and reset writes while holding a key and stick
position.

## Current implementation choice

No Zeus driver yet. Keep both axes and sampled panel state independent. Leave
counter width and destructive reads provisional.
