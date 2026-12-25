---
system: cd32
component: "68EC020 timing"
question: "How long does each 68EC020 instruction take on the CD32, given the manual's case tables, the instruction cache and a Chip RAM bus that grants or denies each colour clock?"
impact: high
impact_note: "raster effects timed by instruction counts; the speed of every title"
filed_from: "[MC68EC020 specification](../../crates/top-m68020/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4908 — 68EC020 instruction timing against Chip RAM arbitration

- **Question** — The manufacturer publishes best case, cache case and worst case clock counts per instruction and addressing mode. Which case applies to a given instruction in a running program (it depends on pipeline alignment and cache hits), how many clocks a Chip RAM or custom-register access takes on this board, and how an access that loses its colour clock to DMA is stretched, are not stated for the CD32.
- **Why it matters** — Programs time raster effects and sample playback by instruction counts, and the processor's share of the bus decides the speed of every title.
- **What the references say** — The MC68020 User's Manual, section 8, gives the case tables, describes overlap and says that the tables only bound the time of a program (official). A rule derived from its worked examples reproduces the two that run from the cache; the clocks an instruction hides behind its last write are known for two instructions only. The Amiga Hardware Reference Manual describes slot sharing for the 68000 only (official, for another processor). WinUAE aligns a Chip RAM transfer to a colour clock and gives it two, plus one for each that DMA takes (single source, no measurement cited).
- **How it could be settled** — Running examples 1 and 2 of the manual through the engine of plan ticket C-21, then project test programs that count colour clocks across instruction sequences on real hardware, with the Copper as the clock.
- **Current implementation choice** — The rule in [the timing specification](../research/cd32/timing.md). The wait for a slot is in `crates/top-aga/src/access.rs`. Alice does not respect the bus lock of `TAS`, `CAS` and `CAS2`. The clock counts of the instructions are not written yet.
