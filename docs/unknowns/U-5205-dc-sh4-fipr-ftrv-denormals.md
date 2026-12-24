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
- **What the references say** — The hardware manual gives the operation as a formula, an error bound for the vector instructions (§6.6.1) and the denormal rules in outline. An instruction table based on the software manual adds that products have 28 bits and are lined up in 30 bits before the sum; it does not say how these two steps round, and it lists no FPU error for the vector instructions.
- **How it could be settled** — A probe program on a console. The public single-step vectors do not settle it: they come from the interpreter of an emulator, which adds the products with the floating point of its host.
- **Current implementation choice** — FIPR and FTRV (`crates/top-sh7750/src/geometry.rs`) cut off the bits that do not fit in the two steps, and with DN clear they use denormalised operands as they are. For the scalar instructions (`crates/top-sh7750/src/fpu.rs`): with DN clear a denormalised operand raises the FPU error, except in FCMP and FTRC; with DN set it counts as a signed zero, and a denormalised result becomes a signed zero that reports underflow and inexact. Tininess is detected on the rounded result.
