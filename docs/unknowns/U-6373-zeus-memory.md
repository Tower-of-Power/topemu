---
system: arcade
component: "Midway Zeus — Zeus II synchronous graphics memory"
question: "Which SDRAM or SGRAM parts, interleave and packed colour/depth strobes implement wave and frame accesses?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6373 — Zeus II synchronous graphics memory

## Question

Which SDRAM or SGRAM parts, interleave and packed colour/depth strobes
implement wave and frame accesses?

## Why it matters

A logical colour array cannot predict pair readback, fill masks or refresh
stalls.

## What the references say

Z 85–90,563–610,801–889 and H 162–192,252–335 expose logical banks and two
packing modes. B 398–403 names PSRAM configuration without establishing video
memory technology.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Inventory markings and clock pins. Test pair masks, 24+24 and 32+16 modes,
last-column carry, row crossings and clear lengths with concurrent scanout.
Count busy cycles.

## Current implementation choice

No Zeus driver yet. Keep port packing explicit and memory geometry
replaceable. Do not size physical chips from host element types.
