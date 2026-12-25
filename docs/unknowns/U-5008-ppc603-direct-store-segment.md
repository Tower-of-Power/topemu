---
system: pippin
component: "PowerPC 603 MMU"
question: "Which bus transfers does the 603 make for a data access to a segment whose T bit is set?"
impact: low
impact_note: "not expected on this machine"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5008 — Direct-store segments on the 603

- **Question** — Which bus transfers does the 603 make for a data access to a segment whose T bit is set?
- **Why it matters** — Not expected on this machine.
- **What the references say** — The plain 603 supports these segments; the 603e does not. A fetch raises ISI. lwarx, stwcx., eciwx and ecowx raise DSI with DSISR bit 5. Floating-point loads and stores raise the alignment exception. Cache instructions do nothing. Other loads and stores use an extended bus protocol (603e user's manual Rev. 1, p. C-16 to C-19).
- **How it could be settled** — Only if software uses such a segment: the bus protocol chapter for the 601 and the 603.
- **Current implementation choice** — The exceptions follow the manual. An integer load or store is reported as unimplemented.
