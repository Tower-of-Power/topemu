---
system: psx
component: "sound"
question: "What does the sound chip decode from a sample block with a shift value of 13 to 15?"
impact: low
impact_note: "only data that no encoder writes, such as a voice that runs into other memory contents"
filed_from: "[sound specification](../../crates/top-psx-spu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4531 — Sample blocks with a reserved shift

- **Question** — What does the sound chip decode from a sample block with a shift value of 13 to 15?
- **Why it matters** — A voice that plays memory that holds no samples makes a different noise.
- **What the references say** — The community hardware specification says that the disc format treats these values as 9, and that the sound chip is reported to have the same shift (`doc (psx-spx)`). One reference emulator does that (`single-source (DuckStation)`). Another keeps only the sign bit of each sample and shifts it by 8 (`single-source (Mednafen)`), with no evidence given.
- **How it could be settled** — A hardware test that plays blocks with each shift value on voice 1 and reads the capture buffer.
- **Current implementation choice** — The three values act as 9.
