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
- **What the references say** — The architecture calls such forms invalid with boundedly undefined results. The 603 manual lists some cases.
- **How it could be settled** — The 603 manual, invalid forms section; reference emulator comparison.
- **Current implementation choice** — Reserved fields are ignored by the decoder.
