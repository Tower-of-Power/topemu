---
system: channelf
component: "Channel F video"
question: "In which phase of the retrace is a requested cell written, and what happens to overlapping requests?"
impact: medium
impact_note: "missing or misplaced cells in programs with tight write loops"
filed_from: "[Channel F board specification](../../crates/top-channelf/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4082 — Write sequencer phase and overlapping requests

**Question** — After the program clears port 0 bit 5, at which dot of which scanline does the sequencer write the cell, and how many steps does it take? Is the address sampled at the write or earlier? If the program sets the bit again, or changes colour, column or row, before the write landed, is the first request lost, moved or corrupted? Is a request released during the retrace itself served in that retrace or the next?

**Why it matters** — The firmware and every game draw through this path with fixed delay loops. A different latency changes which cells appear, most visibly on the faster PAL clock.

**What the references say** — The patent states that one cell is written per scanline, during the horizontal retrace (official). The schematic shows a four-bit shift register held in reset by the port bit and clocked from the horizontal counter (derived, sheet 2); its exact step sequence was not traced. The hardware wiki says software must wait and that cells go missing otherwise (wiki). MAME and ChannelFHawk do not model the sequencer: both store the cell at once when the program sets the bit, so neither can answer.

**How it could be settled** — Tracing the sequencer on sheet 2 state by state; a test program that sweeps the delay between two requests one CPU cycle at a time and shows which cells land.

**Current implementation choice** — A released request waits for the end of the current scanline and is written there with the latches as they are at that instant. When a machine cycle ends on the same clock, the cell takes the latches from before that cycle (ADR-0049 §4). Setting the port bit again before that drops the request.
