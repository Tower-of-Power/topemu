---
system: zeebo
component: "Processor tests"
question: "Is there a public, licence-clean single-step test set for the ARMv5TE and ARMv6 instruction additions?"
impact: medium
impact_note: "without it the new decode tables are proven only by our own tests written from the manual"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5403 — Processor tests: armv6 instruction tests

- **Question** — Is there a public, licence-clean single-step test set for the ARMv5TE and ARMv6 instruction additions?
- **Why it matters** — Without it the new decode tables are proven only by our own tests written from the manual.
- **What the references say** — Public single-step sets cover ARMv4T. Arm's CMSIS 5 `CoreValidation` (Apache-2.0) has expected values for the parallel add and subtract family, `SEL`, saturation, the dual multiplies, packing, extension and `REV`, a few per instruction. Nintendo DS test programs cover the ARMv5TE halfword multiplies and `QDADD`/`QDSUB`, without a stated licence. Not covered by any suite found: `UMAAL`, `SMMLS`, the rounding forms of the most-significant-word multiplies, `LDRD`/`STRD`, and the Thumb encodings of the ARMv6 additions. The table is in the [research note](../research/zeebo/README.md), section 9.
- **How it could be settled** — For the instructions no suite covers, generate vectors on real ARMv6 hardware (a volunteer board) with a small harness of our own.
- **Current implementation choice** — Tests are written by hand from the architecture manual's pseudo-code, one group per instruction family, with edge values for saturation and for each GE flag.
