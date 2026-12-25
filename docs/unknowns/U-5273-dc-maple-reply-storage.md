---
system: dc
component: "Maple transport"
question: "What does the Maple host store after a reply that does not fill 32 bytes, and what when the reply address is outside the permitted range?"
impact: low
impact_note: "programs with a wrong reply address, or that read past a reply"
filed_from: "[Maple host](../../crates/top-holly/src/maple.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5273 — Maple transport: storage of replies

- **Question** — The host writes replies in units of 32 bytes. Which values are in the bytes after a reply of another length? Is a reply to an address outside the range of `SB_MDAPRO` dropped without a sign?
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §5.1.1 and §5.1.6 (official): the rest of the 32 bytes gets "invalid data"; an overrun interrupt comes when memory outside the range is read, but not in the write cycle, and an illegal reply address raises no interrupt either. It also says that DMA happens only inside the range.
- **Current implementation choice** — `top_holly::maple` tells its owner not to store a reply outside the range and raises nothing. The owner decides about the bytes after a reply; leaving them as they are is the proposal.
- **How it could be settled** — A console test that fills the reply buffer with a pattern, sends a device request, and dumps the buffer; and one with the reply address in texture memory.
