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
- **What the references say** — The community hardware specification gives decimal constants and states that the fixed-point resolution is unknown (`doc (psx-spx)`). The reference emulators use eight fraction bits, with a separate loss of low bits in the two parts of green, and round the 15-bit format to the nearest (`consensus`, one takes the formula from the other). They differ in the 4-bit format, rounded (`single-source (Mednafen)`) or cut, and in where a signed 15-bit pixel is rounded. The one that is followed here notes that green is still not exact.
- **How it could be settled** — A hardware test that decodes blocks holding one DC value per plane, for every pair of chroma values.
- **Current implementation choice** — The reading of Mednafen in all points.
