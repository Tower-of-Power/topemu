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
- **What the references say** — The VDP2 User's Manual states the latch point for the scroll registers and the screen mode and leaves other groups open (official in part, unknown for the rest).
- **How it could be settled** — Plan ticket R-06 for the reference emulator's model; then console programs that write each group at a known dot and capture the picture.
- **Current implementation choice** — The crate keeps the written values; the planned renderer copies the whole register file once per line at the start of horizontal blanking (plan decision D6).
