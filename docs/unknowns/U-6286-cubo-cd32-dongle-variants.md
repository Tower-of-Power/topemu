---
system: arcade
component: "Cubo CD32 dongle and per-game PIC variants"
question: "Which titles require a per-game PIC/dongle versus a shared board PIC, and how do absent or mismatched devices fail?"
impact: high
impact_note: "determines RomSetDef device_sets and fingerprint binding per title"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6286 — Cubo CD32 dongle and per-game PIC variants

## Question

Which Cubo CD32 titles run on a bare JAMMA adapter with no PIC, which share a
single board-level PIC, and which require a title-specific or region-specific
security PIC/dongle? What exact observable error or reset occurs when a device
is absent, wrong, or unplugged?

## Why it matters

`top-arcade` binds required auxiliary `device_sets` and board revision flags
into each game recipe and savestate fingerprint. Separating unprotected,
shared-PIC, and per-game-PIC titles prevents misclassifying sets or accepting
mismatched hardware.

## What the references say

- **C5, C6, C7** (`single-source`): WinUAE 3.6.0 notes indicate PIC settings
  include game ID and language parameters, implying per-game or per-variant
  security differentiation on at least some releases.
- Public lists reviewed here do not provide a complete title-by-title matrix
  of which games omit vs require a PIC/dongle.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Cross-check each reported title (`cndypuzl`, `haremchl`, `lsrquiz`,
`lsrquiz2`, `lasstixx`, `mgnumber`, `mgprem11`, `gngstprs`, `cmlracer`,
`eldorado`, `odeontw`, `odeontw2`) against pinned MAME `cubo.cpp` machine
definitions and operator conversion kit notes.

## Current implementation choice

No driver yet. Plan splits P2 (base adapter titles) from P3 (PIC/expanded
titles) pending a verified title-by-title matrix.
