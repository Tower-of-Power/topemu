---
system: pippin
component: "PowerPC 603 core"
question: "Which results change on the 603 when FPSCR[NI] is set?"
impact: low
impact_note: "software that sets NI for speed and depends on denormals being flushed"
filed_from: "[PowerPC 603 floating-point unit](../../crates/top-ppc/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5012 — Non-IEEE mode of the 603 FPU

- **Question** — Which results change on the 603 when FPSCR[NI] is set?
- **Why it matters** — Software that sets NI for speed and depends on denormals being flushed.
- **What the references say** — The architecture lets each processor define the mode. The 603 user manual was not re-read.
- **How it could be settled** — The floating-point chapter of the 603 user manual, then a hardware test.
- **Current implementation choice** — The bit is stored and has no effect.
