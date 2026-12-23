---
system: channelf
component: "Channel F clocks and video timing"
question: "What are the crystals, dividers, dots per line and lines per frame of the second board and of both PAL generations?"
impact: high
impact_note: "three of the four model profiles cannot run without it"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4080 — Clocks and video timing of the second board and the PAL consoles

**Question** — For the System II board (NTSC), the first-generation PAL consoles and the second-generation PAL consoles: the crystal frequency, how the CPU clock and the dot clock are derived, the dots per scanline, the scanlines per row, the rows and lines per frame, and where the tone taps come from on the second board's custom chips.

**Why it matters** — Programs time everything with loops and the video write lands once per scanline, so the CPU clocks per line and per frame decide what is drawn and how fast a game runs. Tone pitch follows the line rate.

**What the references say** — First-generation PAL: a CPU clock of 2.000 MHz is stated by the encyclopedia article and assumed by the hardware wiki (wiki); no crystal or divider was seen. Second-generation PAL: a schematic shows an 8.867238 MHz crystal (secondary, read by OCR) and the encyclopedia gives the CPU clock as the PAL subcarrier times 4/9, about 1.9705 MHz (wiki); the divider itself was not seen. The hardware wiki assumes a 15,625 Hz line for PAL (wiki). Nothing read gives the System II crystal or the PAL frame geometry.

**How it could be settled** — The two Luxor service manuals linked from the hardware wiki's schematics page; a System II schematic; or a capture of the video and clock signals of each model.

**Current implementation choice** — `Model::timing` returns `None` for these three profiles. Where a profile must run before documents are found, the reference emulator's values become the contract and this entry records them.
