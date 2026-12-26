---
system: dc
component: "SH-4 timing"
question: "Which cache, store-queue, bus and pipeline costs are observable on SH7091, and what are the timings of FSCA and FSRRA?"
impact: medium
impact_note: "the Exact profile counts cycles per instruction without a cache or pipeline model"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5204 — SH-4: timing a program can observe

- **Question** — Which titles depend on cache misses, store-queue write-back, bus wait states or pipeline stalls? What issue, latency and pairing rules apply to FSCA and FSRRA? Does an LS result feeding a double operation, FIPR or FTRV have a minimum latency of two or three clocks?
- **Why it matters** — The plan (decision D3) sums the manual's issue-rate and latency figures per instruction and models the cache only functionally.
- **What the references say** — [R-02](../research/dc/sh4.md) records the baseline. Renesas R01UH0456EJ0702 §8.3 pp242–244 excludes stalls and freezes. For FP register writes the text on p243 gives a two-clock minimum, but figure 8.3(e) p246 and table 8.3 exception 3 p257 show three for LS producers (*official*, conflicting). Neither table 8.3 pp249–257 nor REJ09B0318-0600 table 8.3 pp183–191 lists FSCA or FSRRA.
- **How it could be settled** — Time dependent and independent sequences against a console timer. Vary instruction alignment and the gap between FLDI1 and FIPR. Compare FSCA and FSRRA chains with independent operations and pairs from each group.
- **Current implementation choice** — `top_sh7750::timing` has the group, issue rate and latency of each instruction. `Cpu::clocks` adds up the issue rates of a step, with one clock more for a taken conditional branch without a slot. It counts no stall, no pairing of instructions, no cache miss and no wait state. An exception or interrupt entry counts 7 clocks, the figure of TRAPA. FSCA and FSRRA are not in the table of the hardware manual (R01UH0456EJ0702) and count one clock.
