---
system: psx
component: "graphics"
question: "Which texels does a textured rectangle read when its first u coordinate is odd and it is not flipped?"
impact: low
impact_note: "one-pixel shifts in two-dimensional pictures"
filed_from: "[graphics specification](../../crates/top-psx-gpu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4525 — Textured rectangles with an odd first texel

- **Question** — Which texels does a textured rectangle read when its first u coordinate is odd and it is not flipped?
- **Why it matters** — The chip draws rectangles in pairs of pixels. A wrong pair at the start would shift or repeat one column.
- **What the references say** — The community hardware specification does not mention it. The reference emulator draws the texels in plain order and carries a remark that the chip does something else, not yet measured (`single-source (Mednafen)`).
- **How it could be settled** — A hardware test that draws a numbered texture as rectangles with even and odd first u, at even and odd columns, and reads the picture back.
- **Current implementation choice** — Plain order: the texel of column n is the first u plus n.
