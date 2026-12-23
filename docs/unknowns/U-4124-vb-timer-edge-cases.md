---
system: vb
component: "Hardware timer"
question: "What is the initial tick phase and what happens to Z-Stat while the counter stays at zero?"
impact: medium
impact_note: "music tempo and timer-driven effects"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4124 — Timer tick phase and zero-status rules

**Question** — The 20 µs tick counter runs modulo 5 from an initial value the documentation is unsure of, and the clear of Z-Stat interacts with a counter that is still zero.

**Why it matters** — Timer interrupts drive music and raster-style effects.

**What the references say** — Sacred Tech Scroll, timer section: editor note on the initial tick, the non-zero-to-zero rule and the T-Clk-Sel switch decrement (doc-recalled).

**How it could be settled** — A test program that samples TLR/THR against instruction counts after reset.

**Current implementation choice** — Tick phase 0 at reset; Z-Stat cannot be cleared while the counter is zero and the timer is enabled, pending the spec re-read.
