---
system: saturn
component: "VDP2 registers"
question: "Which VDP2 registers take effect at once, at the next line or at the next field?"
impact: high
impact_note: "raster effects, mid-frame mode changes"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4821 — VDP2 register latch points

- **Question** — For each register group (screen mode, scroll, zoom, windows, priority, colour calculation, colour offset, cycle patterns, plane enables), when does a write take effect: immediately, at the next line, or at the next field? Which line and dot is the latch point? What do the undefined screen mode codes select?
- **Why it matters** — Software changes scroll, priority and colour registers in the horizontal blanking interrupt to build raster effects. A wrong latch point moves the effect by a line or breaks it.
- **What the references say** — The VDP2 User's Manual states the latch point for the scroll registers and the screen mode and leaves other groups open (official in part, unknown for the rest). Mednafen draws a line from the registers and memories as they are at its dot 0; the table addresses are read at the first active line only; a write of the vertical scroll of NBG2 or NBG3 restarts the row count of the plane from the next line; DISP acts at once when cleared and at the next field when set (reading of its source, which marks the line 0 rule as open).
- **How it could be settled** — Console programs that write each group at a known dot and capture the picture.
- **Current implementation choice** — The rule of the reference, with a class per register in `latch_class` of `top-vdp2`. A write between two dots 0 never changes the line being drawn.
