---
system: psx
component: "MDEC colour conversion"
question: "What fixed-point width and rounding does the colour conversion use?"
impact: medium
impact_note: "colours differ by one level"
filed_from: "[MDEC specification](../../crates/top-mdec/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4562 — MDEC colour conversion precision

- **Question** — What fixed-point width and rounding does the colour conversion use?
- **Why it matters** — The conversion constants are known as decimal fractions only. The width decides the low bit of each colour.
- **What the references say** — The community hardware specification gives the constants 1.402, 1.772, 0.3437 and 0.7143 and states that the fixed-point resolution is unknown; it also suspects a 9-bit limit somewhere in the path (`doc (psx-spx)`).
- **How it could be settled** — A hardware test that decodes blocks holding one DC value per plane, for every pair of chroma values.
- **Current implementation choice** — Constants with 16 fraction bits and products that truncate toward zero. The 4-bit and 15-bit formats drop the low bits of each 8-bit value without rounding.
