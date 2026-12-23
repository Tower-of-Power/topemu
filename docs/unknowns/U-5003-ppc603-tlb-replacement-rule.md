---
system: pippin
component: "PowerPC 603 MMU"
question: "Which rule maintains the per-set replacement choice that the 603 reports in SRR1[WAY] on a TLB miss?"
impact: medium
impact_note: "which entry a miss handler overwrites; visible only through timing and miss counts"
filed_from: "[PowerPC 603 specification](../../crates/top-ppc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5003 — TLB replacement rule of the 603

- **Question** — Which rule maintains the per-set replacement choice that the 603 reports in SRR1[WAY] on a TLB miss?
- **Why it matters** — Which entry a miss handler overwrites; visible only through timing and miss counts.
- **What the references say** — The manual says the processor supplies the least recently used way. Whether a load with tlbld or tlbli counts as a use, and the state after reset, were not re-read.
- **How it could be settled** — Re-read the memory management chapter of the 603 manual; compare with the reference emulator.
- **Current implementation choice** — A hit marks the other way as the next victim; a load marks the way just loaded as used.
