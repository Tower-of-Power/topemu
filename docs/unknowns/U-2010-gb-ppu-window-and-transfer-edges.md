---
system: gb
component: "Window compare, FIFO restart and scanline overrun"
question: "Which pixel and fetch phase qualify WX=0, WX=166, and moving WX, and how does the raster recover if repeated triggers or writes keep mode 3 running to the line boundary?"
impact: high
impact_note: "Late HBlank changes CPU VRAM access and STAT or HDMA timing"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2010 — Window compare, FIFO restart and scanline overrun

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which pixel and fetch phase qualify WX=0, WX=166, and moving WX, and how does the raster recover if repeated triggers or writes keep mode 3 running to the line boundary?

## Why it matters

Late HBlank changes CPU VRAM access and STAT or HDMA timing. Horizontal desynchronization can change the last pixel or the next line.

## What the references say

SameBoy models window re-entry, WX edge cases, pixel insertion and an overlong transfer path (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/display.c:653–709,1080–1104,1563–1583,1716–1755,1873–1940,2038–2088). Pan Docs disagrees on the CGB WY-latch reset and describes a net WX=0 timing effect (728441ad545534989550d3f6c39782af43800b3b, src/Window.md:18–48 and src/pixel_fifo.md:131–141). Mealybug records repeated triggers on one line (70e88fb90b59d19dfbb9c3ac36c64105202bb1f4, the-comprehensive-game-boy-ppu-documentation.md:35–44).

## How it could be settled

Sweep WX and SCX with and without two same-X objects. Toggle LCDC.5 and vary WY one T-cycle at a time. Capture display strobes, STAT transitions and the next line’s window row on each family.

## Current implementation choice

The dot budget and reference triggers in PPU §2–3. Preserve a deterministic overrun path and the logical cursor independently of the LCD write position.
