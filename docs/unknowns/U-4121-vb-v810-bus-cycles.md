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

**What the references say** — Sacred Tech Scroll, CPU section: explicit research notes (doc-verified). NEC's manual gives the stock counts for a 16-bit bus (official). Mednafen 1.32.1 (single-source): `src/hw_cpu/v810/v810_oploop.inc:616-856` charges the 16-bit-bus counts, the same for every region; `src/vb/vb.cpp` stores WCR and never uses it, so ROM and expansion waits cost nothing there; the four instructions of the Virtual Boy processor (XB, XH, REV, MPYHW) have costs its own comments mark as unknown (`src/hw_cpu/v810/v810_cpu.cpp:1254-1290`). It does not answer the question.

**How it could be settled** — Timer-based measurement programs on a console, one instruction class per run.

**Current implementation choice** — The instruction costs of the PC-FX profile of `top-v810`, with no wait states: `top-vb` keeps WCR and reports the waits it selects, and `top-machine-vb` does not charge them yet.
