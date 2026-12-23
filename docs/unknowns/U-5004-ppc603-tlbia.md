---
system: pippin
component: "PowerPC 603 core"
question: "Does the PowerPC 603 implement tlbia, or is it an illegal instruction?"
impact: low
impact_note: "only if system software uses it"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5004 — tlbia on the 603

- **Question** — Does the PowerPC 603 implement tlbia, or is it an illegal instruction?
- **Why it matters** — Only if system software uses it.
- **What the references say** — The architecture makes tlbia optional. The author recalls that the 603 does not implement it, without a citation.
- **How it could be settled** — The instruction set chapter of the 603 manual.
- **Current implementation choice** — Decoded as `Op::Tlbia`; the executor reports it as unimplemented and changes nothing.
