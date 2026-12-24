---
system: saturn
component: "VDP1 command list"
question: "Do the edge lines of the VDP1 user clipping rectangle belong to the inside or to the outside?"
impact: low
impact_note: "one line of pixels at a window edge"
filed_from: "[VDP1 drawing](../../crates/top-vdp1/src/draw.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4813 — Edges of the VDP1 user clipping rectangle

- **Question** — Are the pixels on the four edge lines drawn in inside mode, in outside mode, or in both?
- **Why it matters** — A split screen made with user clipping shows a gap or an overlap of one pixel.
- **What the references say** — The VDP1 manual (ST-013-R3, p. 84) says that the rectangle with its lines is the drawing area for Cmod = 1 and without its lines for Cmod = 0, while the same page names Cmod = 1 the outside mode. The sentence and the table disagree (official, contradictory).
- **What the reference emulators do** — Both draw the edges in inside mode and leave them out in outside mode (high).
- **How it could be settled** — A console program that draws one sprite across the rectangle in both modes.
- **Current implementation choice** — The inside mode includes the edges and the outside mode leaves them out.
