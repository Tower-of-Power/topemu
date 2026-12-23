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
- **What the references say** — The MC68020 User's Manual, section 8, gives the case tables and the rules for overlap and pipeline refill (official). The Amiga Hardware Reference Manual describes slot sharing for the 68000 only (official, for another processor). The research note found no documentation-class description of the 68EC020 bus cycle against Alice.
- **How it could be settled** — Research-only pass over the reference emulator's cycle-exact 68020 mode (plan ticket R-6), then project test programs that count colour clocks across instruction sequences with the Copper as the clock.
- **Current implementation choice** — No execution engine exists yet. The crate holds only the programming model, the first decode stage, the extension words and the exception frames.
