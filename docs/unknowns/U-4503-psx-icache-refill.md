---
system: psx
component: "CPU instruction cache"
question: "How many words does a cache miss refill, and what does the refill cost?"
impact: medium
impact_note: "timing of every uncached code path; self-modifying code"
filed_from: "[CPU specification](../../crates/top-r3000/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4503 — Extent and cost of an instruction-cache refill

- **Question** — Whether a miss reads from the missing word to the end of the four-word line or the whole line, which valid bits it sets, and how many cycles it takes from RAM and from ROM.
- **Why it matters** — It sets the cost of cold code and decides when stale code stays visible after a write.
- **What the references say** — The community specification describes a refill from the missing word to the end of the line, and a refill size field that shortens a miss on the first word to two words (`doc`). For a line whose tag matches but whose word is not valid it makes two statements that disagree: that all four words are read again, and that the new valid bits are added to the old ones. It gives no settled cycle count.
- **How it could be settled** — The published instruction-cache hardware test, plus a timing loop measured against a timer.
- **Current implementation choice** — The refill reads from the missing word to the end of the line, limited by the size field, and adds those words to the valid ones of the same tag. The core charges nothing for it: the board's bus counts the accesses.
