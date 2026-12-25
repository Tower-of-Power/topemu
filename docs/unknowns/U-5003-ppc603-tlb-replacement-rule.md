---
system: pippin
component: "PowerPC 603 MMU"
question: "Does loading a TLB entry with tlbld or tlbli count as a use of its way on the 603?"
impact: low
impact_note: "which entry a miss handler overwrites; visible only through timing and miss counts"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5003 — TLB replacement rule of the 603

- **Question** — Does loading a TLB entry with tlbld or tlbli count as a use of its way on the 603?
- **Why it matters** — Which entry a miss handler overwrites; visible only through timing and miss counts.
- **What the references say** — The processor reports the least recently used way (603e user's manual, p. 5-28). Whether a load counts as a use, and the state after reset, are not stated.
- **How it could be settled** — A hardware test that loads both ways of a set and reads SRR1[WAY] at the next miss.
- **Current implementation choice** — A hit marks the other way as the next victim; a load marks the way just loaded as used.
