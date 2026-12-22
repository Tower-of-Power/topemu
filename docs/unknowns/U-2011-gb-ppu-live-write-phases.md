---
system: gb
component: "PPU register strobe and bitplane hazards"
question: "Which strobe and data-latch phase is selected by writes to SCX, SCY, LCDC and palette registers on each model, including CGB double speed and immediate LCDC.1 aborts?"
impact: high
impact_note: "One T-cycle can change a mode-3 stall or a visible pixel"
filed_from: "[DMG/CGB PPU spec](../../crates/top-gb-ppu/src/lib.rs) (issue #755)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2011 — PPU register strobe and bitplane hazards

- System — `gb`
- Impact — high
- Source keys and contract — DMG/CGB PPU specification (`crates/top-gb-ppu/src/lib.rs`), R-PPU #755, M-GB epic #742

## Question

Which strobe and data-latch phase is selected by writes to SCX, SCY, LCDC and palette registers on each model, including CGB double speed and immediate LCDC.1 aborts?

## Why it matters

One T-cycle can change a mode-3 stall or a visible pixel. Scroll and tile-address races can combine planes from different patterns.

## What the references say

SameBoy provides register-specific write phases and selector hazards (ea667ad79aa28409f034b1fd6da7304e1844750d, Core/sm83_cpu.c:31–68,130–305 and Core/display.c:874–1107,1951–2034). Currie documents SCY latching and measured LCDC.4 transition effects (70e88fb90b59d19dfbb9c3ac36c64105202bb1f4, the-comprehensive-game-boy-ppu-documentation.md:11–54). The two accounts leave direction and previous-data latch cases to reconcile. See also U-2007.

## How it could be settled

Capture a phase sweep with each tile-plane value distinct. Sweep rising and falling LCDC.4, both OBJ planes, BGP/OBP and writes on either side of the panel pop. Compare the traces in both speeds.

## Current implementation choice

Use PPU §4 and the reference transient write edges. Treat the observed CGB-C/D SCY split as a distinct profile option.
