---
system: pippin
component: "PowerPC 603 core"
question: "Which bits do fres and frsqrte return on the 603?"
impact: medium
impact_note: "software that uses the estimates without refining them, or that compares results bit by bit"
filed_from: "[PowerPC 603 floating-point unit](../../crates/top-ppc/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5013 — Results of fres and frsqrte on the 603

- **Question** — Which bits do fres and frsqrte return on the 603?
- **Why it matters** — Software that uses the estimates without refining them, or that compares results bit by bit.
- **What the references say** — The architecture gives only an error bound. The tables published for later processors of the family may not match the 603.
- **How it could be settled** — A dump of the results on a 603, or a cited emulator source for this processor.
- **Current implementation choice** — Both deliver the rounded quotient, as the reference emulator does for this processor (`DingusPPC` `82aa59be`, `cpu/ppc/ppcfpopcodes.cpp:886-953`). It is inside the error bound of the architecture and is not the value a 603 returns. The tables of a later processor (750CL) are known from a public test program and are not used here.
