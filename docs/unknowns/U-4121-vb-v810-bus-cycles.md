---
system: vb
component: "V810 on the Virtual Boy bus"
question: "How many clocks do loads, stores, bit strings and floating-point cases take on this board?"
impact: medium
impact_note: "timing loops and the drawing race"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4121 — Processor cycle counts on the Virtual Boy bus

**Question** — The documentation marks load, store, I/O, floating-point operand cases, bit-string timings and a branch to the next instruction as needing research.

**Why it matters** — Software that races the drawing pass or the timer depends on instruction cost.

**What the references say** — Sacred Tech Scroll, CPU section: explicit research notes (doc-verified). NEC's manual gives the stock counts for a 16-bit bus (official).

**How it could be settled** — Timer-based measurement programs on a console, one instruction class per run.

**Current implementation choice** — NEC's 16-bit-bus counts with the wait states of WCR, as `top-v810` does for the PC-FX profile.
