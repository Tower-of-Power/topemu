---
system: ngcd
component: "Neo Geo CD IRQ masks, priority and extra vectors"
question: "Which board latch clears at CPU acknowledge, do disabled events latch, and what causes the extra CD vector $17 and early setup mask bit 0?"
impact: high
impact_note: "IRQ ordering at boot"
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0704 — Neo Geo CD IRQ masks, priority and extra vectors

- **Question** — Which board latch clears at CPU acknowledge, do disabled events latch, and what causes the extra CD vector $17 and early setup mask bit 0?
- **Why it matters** — A different handler at the decoder/communication tie or an interrupt during an upload can stall BIOS and games.
- **What the references say** — Geolith has decoder priority and clears its CPU pending bit at IACK while keeping software status. Its VBlank gate keeps a masked event and its timer ignores the extra $FF0004 raster bits. NeoCD puts communication first, gates raster with $0300 and records that zeroing $FF0004 bit 0 may reset real hardware. MAME and FBNeo also model vector $17 ahead of the other CD vectors. The four common source assignments are consensus. Priority and ancillary behavior are single-source per model. The IRQ controller specification lives in `crates/top-ngcd/src/irq.rs`; board pin-location context stays in `crates/top-core/src/ngcd/board.rs`.
- **How it could be settled** — Trace IPL/IACK together with the software acknowledge strobes and decoder signals. Force a simultaneous event, change masks around it, and record any vector $17 and the effect of $FF0004 bit 0.
- **Current implementation choice** — Use the Geolith masks and pending/ack sequence. Generate the four modeled sources. The other vector and setup effects remain unresolved.
