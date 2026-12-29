---
system: arcade
component: "Seta E90 vs E92 motherboard delta"
question: "What are all digital and I/O differences between the Seta E90 and E92 motherboards, including any custom Seta gate arrays or protection ICs?"
impact: medium
impact_note: "determines whether E90 and E92 share one board recipe or two"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6126 — Seta E90 vs E92 motherboard hardware delta

## Question

Beyond the integrated ROMs and extra playfield video chip on E90 versus the
cartridge slot on E92, what digital differences exist between the two Seta
motherboards (memory sizes, bus decoders, I/O CPLDs/custom Seta chips such as
unverified leads naming `ST-0042` / `ST-0043`, reset circuits, and BIOS/PIF)?

## Why it matters

ADR-0075 board recipes and savestate identities must distinguish board
revisions cleanly if software can observe hardware differences between E90 and
E92.

## What the references say

- **MAME and Arcade-Projects PCB summaries** (`consensus`) confirm E90 is a
  dedicated integrated board for *Magical Tetris Challenge* while E92 is the
  modular cartridge motherboard with expanded memory.
- Part numbers such as `ST-0042` / `ST-0043` appeared in secondary search
  summaries and were **not** verified against PCB photographs or primary source
  files in this session.

## How it could be settled

Compare complete IC population lists from verified E90 and E92 PCB photographs
and confirm bus-decode logic for every non-Nintendo IC.

## Current implementation choice

No driver yet. Plan records board revision (E90 vs E92) in Aleck 64 machine
state and identity.
