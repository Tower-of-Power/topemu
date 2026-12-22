---
system: ngcd
component: "Neo Geo CD card mirroring and even write strobe"
question: "Do even byte writes alias an odd card byte, and which high address bits select the SRAM?"
impact: low
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0702 — Neo Geo CD card mirroring and even write strobe

- **Question** — Do even byte writes alias an odd card byte, and which high address bits select the SRAM?
- **Why it matters** — Incorrect mirroring or write lanes can corrupt saves outside the canonical firmware access pattern.
- **What the references say** — The wiki notes that cartridge memory cards answer only word or upper-byte accesses ([Memory card](https://wiki.neogeodev.org/index.php/Memory_card)); whether the CD's internal card behaves the same is part of this question. The [wiki memory map](https://wiki.neogeodev.org/index.php/68k_memory_map) anchors the 8 KiB SRAM at $800000–$803FFF on odd bytes. Geolith aliases through $BFFFFF and allows even writes. NeoCD aliases through $8FFFFF and rejects even writes. MAME maps the canonical window, rejects even writes and returns $FF on the high lane. FBNeo masks the offset to 17 bits and implements only the odd bytes of its first $4000-byte subrange. The canonical read mapping is consensus and outer mirror behavior is single-source per implementation. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Use a disposable card image on a named board, write distinct even/odd strobes across apertures and observe data, DTACK and SRAM enable.
- **Current implementation choice** — Adopt Geolith for aliasing and byte writes. Persist a single 8 KiB store per profile independently from other RAM.
