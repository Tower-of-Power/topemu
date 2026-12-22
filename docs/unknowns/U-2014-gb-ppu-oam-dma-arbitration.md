---
system: gb
component: "OAM DMA restart, bus drive and PPU sampling"
question: "What drives cartridge, WRAM, VRAM and OAM at each startup/restart subphase, and which read, aliased write or DMA byte appears during a conflict?"
impact: high
impact_note: "Code running from HRAM can poll or restart FF46"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2014 — OAM DMA restart, bus drive and PPU sampling

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

What drives cartridge, WRAM, VRAM and OAM at each startup/restart subphase, and which read, aliased write or DMA byte appears during a conflict?

## Why it matters

Code running from HRAM can poll or restart FF46. Conflicts can change OAM or mapper state while a CPU request appears blocked.

## What the references say

Mooneye confirms an old transfer keeps OAM blocked until replacement, and an idle start leaves OAM readable at M1 (31510e12eea6286d36eea060a6adde755e1067aa, acceptance/oam_dma_start.s:21–37). SameBoy changes its transfer cursor immediately and approximates several PPU edges (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/display.c:595–633,824–859 and Core/memory.c:253–268,780–818,1640–1648,1829–1916).

## How it could be settled

Switch between cartridge, WRAM and VRAM pages with different known patterns. Capture OAM and screen output at the first and last byte and both restart slots. Include the same-address CPU exception, echo pages, HALT and more than one cartridge.

## Current implementation choice

Use the Mooneye-observed handoff for ownership and the documented reference byte-conflict rules in PPU §9–10. Track ambiguous phases explicitly.
