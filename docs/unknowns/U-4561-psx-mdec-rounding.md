---
system: psx
component: "MDEC arithmetic"
question: "What are the exact rounding rules of the dequantisation and of the inverse transform?"
impact: medium
impact_note: "decoded pixels differ by one or two levels"
filed_from: "[MDEC specification](../../crates/top-mdec/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4561 — MDEC dequantisation and transform rounding

- **Question** — What are the exact rounding rules of the dequantisation and of the inverse transform?
- **Why it matters** — A different rounding changes low bits of the picture. Hardware test programs compare decoded pictures bit for bit.
- **What the references say** — The community hardware specification marks the DC formula with a question mark, gives the transform rounding as an add of `0xfff` and a division by `0x2000` followed by "or so", and states that its results do not match hardware in every case (`doc (psx-spx)`). It also states that the hardware uses the upper 13 bits of each scale table entry.
- **How it could be settled** — The published hardware test programs for the decoder, run with single non-zero coefficients.
- **Current implementation choice** — The reference formulas as written, with divisions that truncate toward zero, and an arithmetic shift for the scale table entries.
