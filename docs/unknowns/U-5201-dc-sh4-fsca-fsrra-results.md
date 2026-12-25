---
system: dc
component: "SH-4 FPU"
question: "What are the exact result bits of FSCA (sine and cosine) and FSRRA (reciprocal square root) for every input?"
impact: high
impact_note: "3D math of most titles; determinism against hardware and between engines"
filed_from: "[SH-4 decode table](../../crates/top-sh7750/src/decode.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5201 — FSCA and FSRRA result bits

- **Question** — FSCA takes a 16-bit fraction of a turn from FPUL and writes sine and cosine to a pair of single registers; FSRRA writes an approximation of 1/sqrt(x). Both are approximations computed by the processor. Which exact single-precision bit patterns does the SH7091 produce for each input, and how do FPSCR flags and special inputs (zero, negative, denormal, infinity, NaN) behave for FSRRA?
- **Why it matters** — Geometry code uses both heavily. A result that differs in the last bit changes vertex positions, which changes which pixels a triangle covers; it also breaks lockstep between the exact interpreter, a recompiler that might use host instructions, and recorded input movies.
- **What the references say** — Later Renesas SH-4 software manuals describe both instructions and state that the result is an approximation with a bounded error, without the table or the algorithm (*official*, high for existence and operands, nothing on exact bits). The first SH7750 manual revisions do not list the instructions at all; Dreamcast developer documentation and hardware wikis confirm the console part executes them (*inferred*, medium). FSCA has only 65536 distinct inputs, so its full table is measurable.
- **How it could be settled** — A test program on hardware that dumps the FSCA results for all 65536 inputs (a table TopEmu would then own as measured data), and samples FSRRA densely across exponents plus all special inputs with FPSCR before and after. Until then the reference emulator's results are the contract.
- **Current implementation choice** — Both instructions give the number nearest to the exact result (`crates/top-sh7750/src/geometry.rs`), within the documented error of 2^-21. FSCA reports inexact for every angle. FSRRA gives an infinity and a division by zero for a zero, and an invalid operation for a negative number.
