---
system: channelf
component: "Channel F memory"
question: "What do the frame buffer and the cartridge RAM hold at power-on?"
impact: low
impact_note: "the picture before the firmware clears it; programs that read RAM before writing it"
filed_from: "[ADR-0049](../adr/0049-channelf-family.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4103 — Power-on contents of the frame buffer and the cartridge RAM

**Question** — What do the frame buffer, the static RAM behind a 3853 and the 1-bit RAM of two cartridge boards hold after power-on? Is there a pattern that comes back on every start? The processor's own registers are U-4064.

**Why it matters** — The frame buffer is on screen until the firmware has cleared it. A program that reads cartridge RAM before writing it depends on the value.

**What the references say** — No document we read gives the contents. MAME (`src/mame/fairchild/channelf.cpp:307`, commit `43299ee9`) starts with every cell at pin level zero, which is the background colour (single-source).

**How it could be settled** — A capture of the picture from a cold start, repeated on more than one console, and a test program that dumps the cartridge RAM before writing it.

**Current implementation choice** — Fixed values, so that runs repeat: cartridge RAM holds zeros, and ADR-0049 puts every cell on the background colour. The machine crate will do the second; until then `top-channelf` alone starts with zeros in the cells, which is green.
