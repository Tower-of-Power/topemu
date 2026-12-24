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

**Current implementation choice** — The behaviour of the reference is the contract until a console is measured: the 16-bit-bus counts of `top-v810`, the same for every region, and no waits. The six instructions this console adds use the documented counts instead of the reference's. `top-vb` keeps WCR, and `top_machine_vb::bus::wait_clocks` turns the region and WCR into extra clocks for every bus beat, zero today. A measurement changes that function and the behaviour epoch.
