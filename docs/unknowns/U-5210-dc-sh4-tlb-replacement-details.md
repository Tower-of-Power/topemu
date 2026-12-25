---
system: dc
component: "SH-4 memory management unit"
question: "Which accesses move the TLB replace counter, and what does a prohibited LRUI value do?"
impact: low
impact_note: "which TLB entry a program loses; programs that manage the TLB reload it on a miss"
filed_from: "[SH-4 TLBs](../../crates/top-sh7750/src/mmu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5210 — SH-4: details of the TLB replacement

- **Question** — (a) Does MMUCR.URC count every translated data access, or fewer? Does it count the search after a miss in the instruction TLB, an associative write, a PREF or a cache block instruction, and an access that misses? (b) Which entry of the instruction TLB is replaced when LRUI holds a value that the manual prohibits?
- **Why it matters** — LDTLB writes the entry that URC names, so the counter decides which page a program loses.
- **What the references say** — SH7750 hardware manual (R01UH0456EJ0702) §3.2 (*official*): URC is incremented each time the unified TLB is accessed, and not by LDTLB. It does not define an access. The LRUI table lists no result for other values and calls them prohibited.
- **How it could be settled** — A test program on a console that reads MMUCR around single accesses of each kind.
- **Current implementation choice** — `top_sh7750::mmu` counts one for each translated data access, store queue transfer and cache block instruction, and for each fetch that misses in the instruction TLB, also when nothing matches. An associative write, and a PREF outside the store queues, do not count. A prohibited LRUI value selects entry 0.
