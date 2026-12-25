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
- **What the references say** — The community hardware specification gives formulas without fraction bits and states that its results do not match hardware in every case (`doc (psx-spx)`). Two reference emulators agree on four fraction bits, one half taken off the size of each coefficient, and rounding to the nearest in both passes (`consensus`). They differ in the scale table: 13 bits of each entry (`single-source (Mednafen)`, also in the specification) or all 16 (`single-source (DuckStation)`). Both use the zigzag order for a block with scale zero, where the specification says arrival order.
- **How it could be settled** — The published hardware test programs for the decoder, run with single non-zero coefficients.
- **Current implementation choice** — The common reading of the two emulators, with 13 bits of the scale table.
