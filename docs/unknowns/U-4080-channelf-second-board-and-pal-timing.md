---
system: channelf
component: "Channel F clocks and video timing"
question: "What are the crystals, dividers, dots per line and lines per frame of the second board and of both PAL generations?"
impact: high
impact_note: "three profiles rely on reference timing pending hardware measurements"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4080 — Clocks and video timing of the second board and the PAL consoles

**Question** — For the System II board (NTSC), the first-generation PAL consoles and the second-generation PAL consoles: the crystal frequency, how the CPU clock and the dot clock are derived, the dots per scanline, the scanlines per row, the rows and lines per frame, and where the tone taps come from on the second board's custom chips.

**Why it matters** — Programs time everything with loops and the video write lands once per scanline, so the CPU clocks per line and per frame decide what is drawn and how fast a game runs. Tone pitch follows the line rate.

**What the references say** — First-generation PAL: a CPU clock of 2.000 MHz is stated by the encyclopedia article and assumed by the hardware wiki (wiki); no crystal or divider was seen. Second-generation PAL: a schematic shows an 8.867238 MHz crystal (secondary, read by OCR) and the encyclopedia gives the CPU clock as the PAL subcarrier times 4/9, about 1.9705 MHz (wiki); the divider itself was not seen. The hardware wiki assumes a 15,625 Hz line for PAL (wiki). No document read gives the System II crystal or the PAL frame geometry. MAME (`src/mame/fairchild/channelf.cpp`, commit `43299ee9`) runs System II with the first NTSC board's figures, and every PAL set with a 2 MHz CPU clock, 312 lines of 256 half-dots at 4 MHz (64 µs, about 50.08 Hz) and five lines per row. ChannelFHawk (`ChannelF.IEmulator.cs:18`, commit `b4775057`) agrees for the first PAL generation and gives the second the PAL subcarrier times 4/9, about 49.3 Hz, while noting that the figure is contested (secondary). With five lines per row only 62.4 rows fit in 312 lines, so the last rows are never shown.

**How it could be settled** — The two Luxor service manuals linked from the hardware wiki's schematics page; a System II schematic; or a capture of the video and clock signals of each model.

**Current implementation choice** — The profiles run with the MAME rates above (single-source, `channelf.cpp:213–287`). Both PAL profiles use the existing 16 MHz grid. Each frame takes 39,936 CPU clocks or 319,488 ticks. All three profiles retain the first board's row-counter tone model provisionally. The actual clock circuits and tone taps remain open.
