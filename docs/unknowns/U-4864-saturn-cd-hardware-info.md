---
system: saturn
component: "CD block host interface"
question: "Which hardware information words does command 01h return before the first Initialize System?"
impact: medium
impact_note: "firmware probing the CD block at cold start"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4864 — CD hardware information before initialization

- **Question** — Does CR4 change from FF00h to 0600h on initialization?
  Does the drive revision affect any of the three identification words?
- **Why it matters** — A host can read the block identity before it has
  issued Initialize System.
- **What the references say** — The [R-10](../research/saturn/cd-block.md)
  Mednafen reference at f0ee9d59, `src/ss/cdb.cpp:2613–2619`, gives 0002h,
  0000h and 0600h after the status word and flags FF00h before initialization
  as unresolved. This is single-source evidence.
- **How it could be settled** — On identified drive revisions, compare the
  four words after a cold reset, a plain initialization and a software reset.
  Read CR4 only after CMOK and distinguish periodic reports by the status bit.
- **Current implementation choice** — Return the same three identification
  words before and after initialization.
