---
system: gb
component: "Compatibility-mode CRAM, KEY0 and OPRI handover"
question: "Which VBK/CRAM/OPRI reads, writes and auto-increment survive KEY0 selection and FF50 handover on CGB and AGB, and when does the effective priority mode latch?"
impact: medium
impact_note: "A latch exposed through the CPU bus can behave differently from the one controlling pixel order"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2015 — Compatibility-mode CRAM, KEY0 and OPRI handover

- System — `gb`
- Impact — medium
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which VBK/CRAM/OPRI reads, writes and auto-increment survive KEY0 selection and FF50 handover on CGB and AGB, and when does the effective priority mode latch?

## Why it matters

A latch exposed through the CPU bus can behave differently from the one controlling pixel order. Palette setup during boot must survive handover.

## What the references say

SameBoy allows index ports in compatibility, blocks data after boot, and separates OPRI readback from effective order (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/memory.c:629–635,685–712,1448–1457,1629–1696). Pan Docs describes different compatibility readback and calls out the uncertain KEY0 bit 3 mode (728441ad545534989550d3f6c39782af43800b3b, src/CGB_Registers.md:138–187 and src/Palettes.md:63–94).

## How it could be settled

Trace boot-register strobes and CRAM reads before and after FF50 using hardware with controllable boot mapping. Exercise bit 3 and check overlapping sprites with different X and OAM priority.

## Current implementation choice

Follow PPU §7, including separate OPRI register readback and priority latches.
