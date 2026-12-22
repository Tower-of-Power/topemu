---
system: ngcd
component: "Neo Geo CD upload ownership and consumer visibility"
question: "How do request/release strobes, upload enable, bank bounds and DMA interact with the four memory consumers?"
impact: high
impact_note: upload during boot and streaming
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0705 — Neo Geo CD upload ownership and consumer visibility

- **Question** — How do request/release strobes, upload enable, bank bounds and DMA interact with the four memory consumers?
- **Why it matters** — Local BIOS uploads and streaming PCM/sprite traffic rely on visibility and the selected lane.
- **What the references say** — Geolith requires requests for CPU access and bypasses them for DMA. NeoCD applies the access checks to DMA too and reports sprite blanking on a real machine while the bus is requested. MAME bypasses a global write-enable check, bounds Z80 uploads and has a PCM fall-through for certain Z80-selected writes. FBNeo has its own video and request side effects. These are single-source claims per source where they differ. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Capture grant, ownership and readback before/after request/release, swap selected areas while a request is pending and exercise a DMA with and without the matching request. Record render and sample progression and probe upper bank bits.
- **Current implementation choice** — Use Geolith lanes, guarantees for CPU accesses, separate display latches and the DMA bypass. Hold Z80 execution on bus request.
