---
system: intv
component: "STIC picture"
question: "How many border pixels and lines does a console show around the displayed area, and where on the scan line does the displayed area begin?"
impact: low
impact_note: "size of the border; no program can see it"
filed_from: "[machine crate](../../crates/top-machine-intv/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4314 — STIC picture: border size and raster position

- **Question** — How many border pixels and lines does a console show around the displayed area, and where on the scan line does the displayed area begin?
- **Why it matters** — It sets the size of the border on screen. No program can observe it.
- **What the references say** — MAME uses 13 pixels on the left, 17 on the right and 12 pixel rows (24 scan lines) above and below, and calls the values approximate (`src/mame/mattel/stic.h:38-44`). No measurement of a console was found.
- **How it could be settled** — Capture the composite output of a console with a border in a bright colour, and measure sync, blanking, border and picture on one line and over one field.
- **Current implementation choice** — The MAME sizes. The displayed area takes the last 192 lines before the interrupt, which follows from the schedule of U-4300, and a line starts at its left border on a machine cycle.
