---
system: pippin
component: "PowerPC 603 core"
question: "Does the 603 with FPSCR[NI] set treat denormal operands as zero, and which status bits does a flushed result set?"
impact: low
impact_note: "software that sets NI for speed and depends on denormals being flushed"
filed_from: "[PowerPC 603 floating-point unit](../../crates/top-ppc/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5012 — Non-IEEE mode of the 603 FPU

- **Question** — Does the 603 with FPSCR[NI] set treat denormal operands as zero, and which status bits does a flushed result set?
- **Why it matters** — Software that sets NI for speed and depends on denormals being flushed.
- **What the references say** — A denormal result is replaced by a zero of the same sign (603e user's manual, p. 2-24). Operands and status bits are not described.
- **How it could be settled** — A hardware test.
- **Current implementation choice** — Results are flushed; the status bits are those of the denormal result; denormal operands keep their value.
