---
system: dc
component: "SH-4 timing"
question: "Which SH-4 timing detail can a program observe: cache misses, store-queue write-back, and the bus cost of each area as the boot ROM configures it?"
impact: medium
impact_note: "the Exact profile counts cycles per instruction without a cache or pipeline model"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5204 — SH-4: timing a program can observe

- **Question** — Whether any title depends on instruction-cache or operand-cache miss cost, on the duration of a store-queue write-back to the tile accelerator, or on the wait states the boot ROM programs for each area, beyond the per-instruction figures of the manual.
- **Why it matters** — The plan (decision D3) sums the manual's issue-rate and latency figures per instruction and models the cache only functionally.
- **What the references say** — The hardware manual tabulates issue rates and latencies, without stalls and cache misses, and gives the bus timing per area setting. Neither says what software on this console depends on.
- **How it could be settled** — Timing probes on a console against the on-chip timer; the reference emulator's cycle model as contract meanwhile.
- **Current implementation choice** — `top_sh7750::timing` has the group, issue rate and latency of each instruction. `Cpu::clocks` adds up the issue rates of a step, with one clock more for a taken conditional branch without a slot. It counts no stall, no pairing of instructions, no cache miss and no wait state. An exception or interrupt entry counts 7 clocks, the figure of TRAPA. FSCA and FSRRA are not in the table of the hardware manual (R01UH0456EJ0702) and count one clock.
