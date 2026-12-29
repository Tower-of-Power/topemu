---
system: arcade
component: "NAOMI Multiboard expansion"
question: "Which edge publishes a shared bank to secondary boards and how does reset affect unconsumed words?"
impact: high
impact_note: "Three-screen synchronisation and role handoff"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5880 — NAOMI Multiboard expansion

## Question

Which edge publishes a shared bank to secondary boards and how does reset
affect unconsumed words?

## Why it matters

Publishing a bank too soon can mix two successive scene updates on one side
screen. Reset can leave the main board waiting for an absent reader.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[MB 275–285,587–609,628–831] uses opposite banks and software synchronisation.
[N 358–359] identifies a three-screen population without timing.

## How it could be settled

Use a unique word sequence per node. Change status before, during and after a
secondary read and DMA. Trace ready, IRQ, first visible word and reset on each
connector. Repeat with one unoccupied slot.

## Current implementation choice

No NAOMI driver exists at filing. Use one shared backing and saved ownership
per slot. Never use host process scheduling to order writes.
