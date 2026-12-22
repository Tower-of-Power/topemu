---
system: ngcd
component: "Neo Geo CD oversized decoder descriptors"
question: "Does hardware stream more data, truncate or refuse a DMA request whose word count exceeds the decoder byte count or buffer?"
impact: low
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0710 — Neo Geo CD oversized decoder descriptors

- **Question** — Does hardware stream more data, truncate or refuse a DMA request whose word count exceeds the decoder byte count or buffer?
- **Why it matters** — The Art of Fighting bonus stage is reported to issue a $20000-word PCM descriptor under CDZ firmware. Audio data and firmware progress depend on actual consumption and pointer updates.
- **What the references say** — Geolith caps the word count to the positive decoder byte bound, wraps its buffer, and optionally rewrites a matching guest length field to fix this game. NeoCD and FBNeo carry a length workaround. MAME refuses invalid decoder transfers and spans beyond its buffer bound. These are single-source workaround decisions. No original-hardware capture was found in the references or owner notes. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Capture decoder address/count, SRAM writes, DTE flags and subsequent descriptor addresses while replaying the guest request on a named CDZ. Vary descriptor length independently with synthetic media.
- **Current implementation choice** — Use unhacked Geolith count, address and completion behavior. Leave the guest length rewrite out of the contract.
