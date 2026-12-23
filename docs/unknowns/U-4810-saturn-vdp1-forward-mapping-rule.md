---
system: saturn
component: "VDP1 rasteriser"
question: "Which pixels does VDP1 plot, and how often, when it draws lines, scaled and distorted sprites and polygons?"
impact: high
impact_note: "every 3D title; half transparency and mesh artefacts"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4810 — VDP1 edge stepping and plotting rule

- **Question** — For a line, which pixels are plotted (which end is the start, how ties are broken)? For a shape drawn between two edges, how are the edge points stepped, how many texture lines are drawn, where is the extra anti-aliasing pixel placed, and how are texture coordinates stepped along a line, with high-speed shrink and with end codes? How many bits of a coordinate take part, and do undefined command codes mirror defined ones?
- **Why it matters** — The output must match pixel for pixel: holes, doubly plotted half-transparent pixels and mesh patterns are visible and software is tuned to them.
- **What the references say** — The VDP1 User's Manual describes the principle (lines between two edges, an anti-aliasing pixel on diagonal steps, pixels possibly written twice) and not the arithmetic (official for the principle, unknown for the rule).
- **How it could be settled** — Plan ticket R-05: the reference emulator's rule and the hardware test programs that publish frame buffer dumps; then our own vectors compared on a console through the frame buffer read window.
- **Current implementation choice** — The crate decodes the command table and draws nothing yet (plan tickets V1-04 to V1-08).
