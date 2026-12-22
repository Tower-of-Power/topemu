---
system: snes
component: "Cx4 host ROM ownership and vector overlay"
question: "When do busy states gate host PRG and expose the shadow vectors, and what drives reads of the remaining addresses?"
impact: high
impact_note: "changes what the S-CPU fetches during Cx4 work."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3031 — Cx4 host ROM ownership and vector overlay

- System — `snes`
- Impact — high
- Source keys and contract — [Cx4 specification](../../crates/top-core/src/snes/chips/cx4.rs), behaviour 7, S-SNES-CX4 #913, M-SNES epic #651

## Question

Which busy operations gate the S-CPU's PRG reads, when does the vector overlay appear and what do disabled ROM and unmapped chip registers read?

## Why it matters

Code executing from WRAM can still take an interrupt during Cx4 activity. A vector fetch across a takeover edge could observe different sources for the low and high byte.

## What the references say

Mesen2 maps PRG directly and lists contention and open bus as unfinished (`Cx4.cpp:14–48,286–327`). ares and bsnes v115 substitute an I/O slice at $00:FFC0–FFFF (including the vector window) and return open bus elsewhere in occupied PRG space (`ares/sfc/coprocessor/hitachidsp/memory.cpp:42–51`, `bsnes/sfc/coprocessor/hitachidsp/memory.cpp:42–51`). Fullsnes discusses the overlay but leaves the enable condition unsettled.

## How it could be settled

Run a WRAM-resident S-CPU probe with distinct PRG, vector-latch and open-bus signatures. Read ordinary PRG, vector bytes and register holes under a cache hit, pending bus access, refill, DMA and suspend. Capture cartridge select and data over the busy transition on both board types.

## Current implementation choice

Use Mesen2's ordinary PRG read during each state and zero for mapped register holes, as specified in note 7. The vector bytes remain readable at their direct register addresses.
