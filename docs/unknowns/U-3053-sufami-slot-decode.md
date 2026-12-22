---
system: snes
component: "Sufami Turbo slot apertures and stock empty-slot behavior"
question: "Which low-address mirrors decode for the two sockets, what capacity does each production SRAM board expose, and what does the stock BIOS display for each empty-slot combination?"
impact: medium
impact_note: "A linked title may read the lower half of a bank, and equal ROM bytes with different SRAM layouts need different save bindings."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3053 — Sufami Turbo slot apertures and stock empty-slot behavior

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

Which low-address mirrors decode for the two sockets, what capacity does each production SRAM board expose, and what does the stock BIOS display for each empty-slot combination?

## Why it matters

A linked title may read the lower half of a bank, and equal ROM bytes with different SRAM layouts need different save bindings.

## What the references say

Mesen2 [2] uses upper halves and fixed title-based RAM sizes. ares [3] describes wider windows and header or database sizing. MAME [5] agrees on the narrow upper-half RAM windows. Fullsnes [6] reports a Slot B lower-half SRAM use. Snes9x public usage [10] documents all four compositions, without resolving the stock B-only prompt.

## How it could be settled

Use a named PT-923 with synthetic ROM and SRAM probes in each slot to sweep the edges and test absence. Record startup screens with each slot population.

## Current implementation choice

Use the Mesen2 windows in note 9, explicit empty sockets in note 10, and verified media-specific SRAM in note 11.
