---
system: ngcd
component: "Decoder IRQ lifetime"
question: "Does DECI expire without a STAT3 read, and how are DECI, DTEI, board ack and CDD IRQ phased per board?"
impact: high
impact_note: lost sector service
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0722 — decoder irq lifetime

- **Question** — Does DECI expire without STAT3 read, what happens on disable/masking, and how are DECI, DTEI, board acknowledgment and CDD IRQ phased on each board?
- **Why it matters** — IRQ coalescing can lose sector service even while bytes remain in SRAM.
- **What the references say** — `ref: geolith@b165a0d:src/geo_lc8951.c:155-165,236-247` and `ref: geolith@b165a0d:src/geo_cd.c:1793-1813` give post-publication DECI and a distinct, locally pending DTEI (single-source (Geolith)). `ref: neocd_libretro@b1e04c7:src/timergroup.cpp:165-213` samples the old pending level (single-source (NeoCD)).
- **How it could be settled** — Capture decoder INT, transfer requests and CDD /IRQ while varying STAT3 and board acks, then repeat at the 2× sector phase.
- **Current implementation choice** — Publish before requesting decoder IRQ, keep IRQ latches separate, and use Geolith STAT3 and DTACK behavior until measured.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
