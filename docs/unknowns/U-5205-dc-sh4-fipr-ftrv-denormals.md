---
system: dc
component: "SH-4 FPU"
question: "What are the exact result bits of FIPR and FTRV, and how are denormalised operands and results handled with FPSCR.DN clear and set?"
impact: medium
impact_note: "geometry code of every 3D title uses the vector instructions"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5205 — SH-4 FPU: FIPR, FTRV and denormals

- **Question** — The order of additions and the rounding of intermediate products in FIPR and FTRV (the manual allows an error bound instead of an IEEE result), and the exact behaviour of denormalised numbers: the FPU error exception with DN clear, flush to zero with DN set, per instruction.
- **Why it matters** — Vertex positions come out of these instructions; a different last bit can change which tile a vertex falls in.
- **What the references say** — The software manual gives the operation as a formula, an error bound for the vector instructions, and the denormal rules in outline.
- **How it could be settled** — The single-step test vectors recorded from hardware; a probe program on a console.
- **Current implementation choice** — FIPR and FTRV are not implemented. For the scalar instructions (`crates/top-sh7750/src/fpu.rs`): with DN clear a denormalised operand raises the FPU error, except in FCMP and FTRC; with DN set it counts as a signed zero, and a denormalised result becomes a signed zero that reports underflow and inexact. Tininess is detected on the rounded result.
