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

**What the references say** — The patent and the encyclopedia article describe the four backgrounds and the white-on-black rule (official and wiki); the hardware wiki names the two columns (wiki). None of the documents read gives the bit encoding or colour values. The colour circuit is on the schematic sheets (a multiplexer, a decoder and a latch were identified on sheet 2), but the mapping was not traced. MAME (`src/mame/fairchild/channelf_v.cpp:9`, `:46`, commit `43299ee9`) and ChannelFHawk (`ChannelF.IVideoProvider.cs:13`, commit `b4775057`) use the same table: bit 1 of each of the two cells takes part, and the same eight RGB values follow (consensus, but the second follows the first and neither cites a measurement).

**How it could be settled** — Tracing the colour-select parts on the schematic; a capture of the composite output for each combination.

**Current implementation choice** — `Video::background` and `Colour::rgb` use the references' table. In stored (program) polarity: both bits set is black, column 125 clear is light blue, column 126 clear is light grey, both clear is light green.
