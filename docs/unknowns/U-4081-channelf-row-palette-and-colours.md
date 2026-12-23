---
system: channelf
component: "Channel F video"
question: "How do the cells in columns 125 and 126 select a row's background, and what are the colour values?"
impact: medium
impact_note: "wrong colours, not wrong behaviour"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4081 — Row palette encoding and colour values

**Question** — Each row's background (black, light grey, light green or light blue) is chosen by its cells in columns 125 and 126. Which bit of which cell selects what? What are the output levels of the three foreground colours and the four backgrounds, per model, as RGB or as luma and chroma?

**Why it matters** — Every picture depends on it. The black background also turns every foreground colour white, which programs use for monochrome text.

**What the references say** — The patent and the encyclopedia article describe the four backgrounds and the white-on-black rule (official and wiki); the hardware wiki names the two columns (wiki). None of the sources read gives the bit encoding or colour values. The colour circuit is on the schematic sheets (a multiplexer, a decoder and a latch were identified on sheet 2), but the mapping was not traced.

**How it could be settled** — Tracing the colour-select parts on the schematic; a capture of the composite output for each combination.

**Current implementation choice** — `Video::row_palette` returns the two raw cell values and leaves the mapping to the presentation code, which must adopt the reference emulator's table until the circuit is traced.
