---
system: pippin
component: "PowerPC 603 exceptions"
question: "Which machine state register bits does rfi restore from SRR1 on the 603, and does it clear TGPR and POW?"
impact: resolved
impact_note: "return from the TLB miss handlers"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5007 — MSR bits restored by rfi on the 603

- **Question** — Which machine state register bits does rfi restore from SRR1 on the 603, and does it clear TGPR and POW?
- **Why it matters** — Return from the TLB miss handlers.
- **What the references say** — rfi copies manual bits 16-23, 25-27 and 30-31 of SRR1 (Programming Environments Manual, p. 8-155). The four shadow registers are left when the handler returns.
- **How it could be settled** — Settled by the manual.
- **Current implementation choice** — rfi restores the architecture bits and clears TGPR and POW.
