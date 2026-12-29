---
system: arcade
component: "NAOMI DIMM power domains"
question: "Which game-memory ranges and validity indicators survive host reset, daughterboard reset and power loss?"
impact: medium
impact_note: "Warm starts, interrupted loading and persistent cache identity"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5853 — NAOMI DIMM power domains

## Question

Which game-memory ranges and validity indicators survive host reset,
daughterboard reset and power loss?

## Why it matters

A warm boot may skip a reload. Preserving an interrupted transfer as valid
would make the next boot depend on stale data.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[D 51–68,692–709,1109–1121] separates host reset and installed firmware. [NET
857–878] reports memory configurations without defining electrical retention.

## How it could be settled

Record reset pins, module power, boot status and whether media is reread after
loading a synthetic fixture. Compare host-only reset, whole-unit power cycle
with known battery state and interruption during transfer.

## Current implementation choice

No NAOMI driver exists at filing. Keep volatile pages in snapshots. Do not
promise persistent warm boot until the power-domain behaviour is established.
