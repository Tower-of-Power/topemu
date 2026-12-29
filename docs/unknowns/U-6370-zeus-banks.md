---
system: arcade
component: "Midway Zeus — Zeus II ROM decode"
question: "What drives bank 3 and unpopulated lanes, and when do size and bank controls take effect?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6370 — Zeus II ROM decode

## Question

What drives bank 3 and unpopulated lanes, and when do size and bank controls
take effect?

## Why it matters

A wide window and several socket arrangements can expose different aliases to
DMA and instruction fetch.

## What the references say

B 82–99,482–495,540–554 configures three banks behind two select bits. B
1203–1205,1711–1745,1779–1810,1935–1958 distinguishes split sockets and
partially populated apertures.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Compare address and chip-enable signals for all bank codes on boards with full
and split sockets. Observe the first access after a selector write and after
warm reset.

## Current implementation choice

No Zeus driver yet. Keep population separate from allocated length. Never let
a fourth code index past storage or silently fold it to bank zero.
