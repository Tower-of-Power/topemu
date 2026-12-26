---
system: saturn
component: "VDP1 frame buffers"
question: "Which dot commits a frame change and how much of a partial erase is visible on hardware?"
impact: high
impact_note: "every frame of every program that draws"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4811 — Lines of the VDP1 erase and frame buffer change

- **Question** — Where in the final blanked line does the exchange occur,
  and which word is the last one written when erase time runs out?
- **Why it matters** — A change can interrupt drawing and start another
  list. An incomplete erase leaves earlier frame data visible.
- **What the references say** — [R-05, erase and exchange](../research/saturn/vdp1.md#u-4811-erase-and-exchange)
  separates Sega's access windows and capacity estimate (official S
  pp. 35, 38–41, 49–50) from the models. Both latch the rectangle and
  fill on exchange (consensus M6, Y4). Mednafen measures between rising
  H-blanks on the first inactive and last field lines and checks after
  eight-word groups (single-source M6–M7). Ymir changes at the left
  border, deducts 113 clocks per raster and checks after individual
  words (single-source Y4–Y5).
- **How it could be settled** — Give the two buffers distinct colours.
  Sample the draw window around V-blank-out and the next H-blank-in in
  automatic and manual modes. Vary rectangle width at constant area and
  record the first untouched word, then repeat with nonzero Y1 during
  display to separate erase-row order from scan-line order.
- **Current implementation choice** — The board starts timing at H-blank-in
  but ends at the line step that signals V-blank-out, earlier than the
  next rising H-blank. It advances display erase at active H-blank-in.
  The chip charges eight clocks per row plus eight per eight words
  (`crates/top-machine-saturn/src/devices.rs:498–530`,
  `crates/top-vdp2/src/raster.rs:127–136,239–245`,
  `crates/top-vdp1/src/frame.rs:66–118,129–159`).
