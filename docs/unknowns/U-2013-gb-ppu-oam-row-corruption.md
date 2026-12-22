---
system: gb
component: "DMG and MGB OAM corruption row/strobe rules"
question: "Which row latch and data sources participate in each CPU read, write or combined IDU cycle, including start/end of scan and concurrent OAM DMA?"
impact: high
impact_note: "The CPU can change sprites without a successful OAM memory write"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2013 — DMG and MGB OAM corruption row/strobe rules

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which row latch and data sources participate in each CPU read, write or combined IDU cycle, including start/end of scan and concurrent OAM DMA?

## Why it matters

The CPU can change sprites without a successful OAM memory write. Unit-dependent cases need deterministic profile choices.

## What the references say

Pan Docs describes both combined read+IDU and write patterns (728441ad545534989550d3f6c39782af43800b3b, src/OAM_Corruption_Bug.md:58–111). SameBoy uses a more detailed read-row table and cites unit-specific differences (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/memory.c:29–249,540–619,1373–1418). See SM83 §10 and U-2003 for the separate question of emitted events.

## How it could be settled

Run read, write and IDU sequences against independent data in every word of each OAM row, sweep CPU phase across the scan and repeat on several specimens of each DMG/MGB revision.

## Current implementation choice

Use SameBoy read/write patterns and the SM83 event contract in PPU §8. Retain the IDU field for a future qualified combined event.
