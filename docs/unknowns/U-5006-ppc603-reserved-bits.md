---
system: pippin
component: "PowerPC 603 decode"
question: "Which instructions with a non-zero reserved field does the 603 execute, and which does it reject as illegal?"
impact: low
impact_note: "malformed encodings only"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5006 — Reserved instruction bits on the 603

- **Question** — Which instructions with a non-zero reserved field does the 603 execute, and which does it reject as illegal?
- **Why it matters** — Malformed encodings only.
- **What the references say** — The architecture calls such forms invalid with boundedly undefined results (Programming Environments Manual, ch. 4 and 8). The 603e user's manual does not say which ones trap.
- **How it could be settled** — A hardware test, or a comparison with the reference emulator.
- **Current implementation choice** — Reserved fields are ignored by the decoder.
