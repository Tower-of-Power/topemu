---
system: 3do
component: "Presentation enhancements"
question: "Where do the finer samples of a CEL pixel sit relative to the position bits that drive display interpolation?"
impact: low
impact_note: "half-pixel placement of an enhanced picture only"
filed_from: "[3DO presentation enhancements](../research/tdo-presentation-enhancements.md) (issue #907)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3826 — Placement of finer samples against the position bits

- **Question** — A frame buffer pixel carries a horizontal and a vertical position bit that place its colour on one side of the output cell. Which finer sample belongs to each of the output dots of that cell?
- **Why it matters** — A wrong choice moves enhanced pixels by half a pixel against native neighbours. This would be visible where a CEL meets a picture drawn by the CPU.
- **What the references say** — The [MADAM specification](../../crates/top-madam/src/lib.rs), note 8, takes the bits from the fraction of the CEL origin, from the decoded pixel or from the frame buffer (`official`). The [CLIO specification](../../crates/top-clio/src/vdlp.rs), quirk 2, uses them for distance weights that are themselves unmeasured ([U-1041](U-1041-madam-interpolation.md)). Neither describes more than one sample per pixel.
- **How it could be settled** — Draw synthetic edges at known sub-pixel positions with each setting of the bits. Compare the centre of the edge in the interpolated native output with each candidate placement.
- **Current implementation choice** — None. The design uses the output dot order, left to right and top to bottom, until this is compared.
