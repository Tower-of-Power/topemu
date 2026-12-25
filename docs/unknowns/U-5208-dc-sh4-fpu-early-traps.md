---
system: dc
component: "SH-4 FPU exceptions"
question: "For which operands does an enabled overflow, underflow or inexact exception trap before the result is known?"
impact: low
impact_note: "programs that enable FPU traps; the usual setting has them off"
filed_from: "[SH-4 FPU](../../crates/top-sh7750/src/fpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5208 — SH-4 FPU traps raised before the result is known

- **Question** — With an enable bit set, the SH-4 traps on operand exponents that could overflow or underflow, not only on an actual exception. Which exact conditions apply per instruction, do they apply when an operand is a zero, and what do the cause and flag fields hold when the result turns out fine?
- **Why it matters** — A program that enables these traps handles them in software and reads the cause field. Few programs do.
- **What the references say** — The public SH instruction summary (<https://shared-ptr.com/sh_insns.html>) lists an exponent range per instruction (*secondary*, medium). Two entries look wrong: FSUB repeats the sign condition of FADD, and FMAC adds two biased exponents without removing the bias. It also says that enabling the inexact exception always traps.
- **How it could be settled** — Read the FPU exception section of the SH-4 software manual. Then a test program on hardware that enables one exception at a time and logs FPSCR in the handler for operands at both sides of each limit.
- **Current implementation choice** — The listed ranges, applied only when the operands are normalised numbers (the addend of FMAC may be zero). FSUB uses the sign after negation, FMAC removes the bias once. The cause field holds what the computed result reports, which can be nothing.
