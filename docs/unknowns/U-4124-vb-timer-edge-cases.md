---
system: vb
component: "Hardware timer"
question: "What is the start value of the tick counter, and which state do a reload write and a zero-status clear act on?"
impact: medium
impact_note: "music tempo and timer-driven effects"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4124 — Timer tick phase and zero-status rules

**Question** — The 20 µs tick counter runs modulo 5. The documentation starts it at zero, and its editor notes that hardware may start at 4 and count down. A write to the reload registers resets "the current timer tick to the beginning of its wait interval": it is not clear whether that includes the tick counter. A write that disables the timer and clears Z-Stat together is said not to clear it, which conflicts with the general rule when the counter is not zero.

**Why it matters** — Timer interrupts drive music and raster-style effects.

**What the references say** — Sacred Tech Scroll, timer section, read in full on 2026-12-24 (doc-verified). Mednafen 1.32.1 (`src/vb/timer.cpp:40-150`) has no tick counter: it counts periods of 2,000 or 500 clocks from the moment the timer is enabled, and loads a new reload value at the next period. It is no help on these points.

**How it could be settled** — A test program that samples the counter against instruction counts.

**Current implementation choice** — Tick counter 0 at reset; a reload write clears the 20 µs phase and the tick counter; a write that disables an enabled timer never clears Z-Stat.
