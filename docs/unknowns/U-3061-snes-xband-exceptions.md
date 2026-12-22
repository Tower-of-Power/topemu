---
system: snes
component: "XBAND exceptions"
question: "Which vector cycles qualify with D5 set, and when does the new map take effect?"
impact: high
impact_note: "returns into the XBAND OS from running games"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3061 — What does mapping control D5 qualify on the SNES bus?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — returns into the XBAND OS from running games.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Cross-family mapping register assignment. D5 is the SNES exception enable field.

## Question

Which native or emulation vector cycles count as exceptions, how does the transition control qualify them, and on which bus cycle does the ASIC change the selection?

## Why it matters

Too-wide vector decoding can redirect ordinary reads or a game interrupt. Late activation can fetch a vector or handler from the wrong device.

## What the references say

The MD spec and Fullsnes (single-source for the cross-family assignment) identify D5 as the SNES field and D6 as the Genesis field. The patent (official design) demonstrates a vector-triggered transition mainly with 68000 examples. Neither specifies the SNES address comparator and access qualifiers on retail hardware.

## How it could be settled

Toggle D5 with D6 clear. Compare synthetic COP, BRK, NMI and IRQ entry in both CPU modes with ordinary reads and DMA reads of those same addresses. Observe the source of each vector byte and the first handler fetch. Repeat while varying transition control D2.

## Current implementation choice

Stage 1 only. Carry the D5 assignment into the SNES adapter contract and leave the exact vector set and edge pending.
