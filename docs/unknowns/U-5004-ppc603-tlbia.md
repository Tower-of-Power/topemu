---
system: pippin
component: "PowerPC 603 core"
question: "Does the PowerPC 603 implement tlbia, or is it an illegal instruction?"
impact: resolved
impact_note: "only if system software uses it"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5004 — tlbia on the 603

- **Question** — Does the PowerPC 603 implement tlbia, or is it an illegal instruction?
- **Why it matters** — Only if system software uses it.
- **What the references say** — Not implemented: the instruction is illegal on the 603 family (603e user's manual, p. 2-44 and 5-17).
- **How it could be settled** — Settled by the manual.
- **Current implementation choice** — An illegal-instruction program exception. The decoder keeps the name for the disassembler.
