---
system: pippin
component: "PowerPC 603 core"
question: "Which operands make a multiply take each of its possible clock counts?"
impact: low
impact_note: "timing of code dominated by multiplies"
filed_from: "[PowerPC 603 instruction cost](../../crates/top-ppc/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5015 — Clocks of a multiply on the 603

- **Question** — Which operands make a multiply take each of its possible clock counts?
- **Why it matters** — Timing of code dominated by multiplies.
- **What the references say** — The 603e manual lists several values for each instruction (2 or 3 for `mulli`, 2 to 5 for `mullw` and `mulhw`, 2 to 6 for `mulhwu`; table 6-4) and does not give the rule that selects one.
- **How it could be settled** — A timed loop on a 603 or 603e over operands of different sizes, or a cited source for the multiplier.
- **Current implementation choice** — The cost table gives the shortest and the longest value. `top-machine-pippin` charges the shortest.
