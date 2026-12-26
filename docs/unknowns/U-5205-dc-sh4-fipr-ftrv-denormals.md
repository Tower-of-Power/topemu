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
- **What the references say** — Renesas REJ09B0318-0600 §§9.31 and 9.47 pp270–271, 306–308 specify 28-bit products, alignment to 30 bits, addition and final normalization and rounding (*official*, high). They leave the intermediate rounding details open. The instruction descriptions omit FPU error from their exception lists, while §6.5 pp127–128 gives a general denormal-input rule with DN clear.
- **How it could be settled** — A probe program on a console. The public single-step vectors do not settle it: they come from the interpreter of an emulator, which adds the products with the floating point of its host.
- **Current implementation choice** — FIPR and FTRV (`crates/top-sh7750/src/geometry.rs`) cut off the bits that do not fit in the two steps, and with DN clear they use denormalised operands as they are. For the scalar instructions (`crates/top-sh7750/src/fpu.rs`): with DN clear a denormalised operand raises the FPU error, except in FCMP and FTRC; with DN set it counts as a signed zero, and a denormalised result becomes a signed zero that reports underflow and inexact. Tininess is detected on the rounded result.
