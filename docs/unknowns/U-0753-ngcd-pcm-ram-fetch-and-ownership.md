---
system: ngcd
component: "PCM RAM fetch and ownership"
question: "How do the CD boards resolve ADPCM-A addresses above 1 MiB, and what does a playing voice read when NEO-VOC/NEO-YSA switches PCM DRAM ownership to the CPU/DMA at a coincident fetch?"
impact: medium
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0753 — PCM RAM address decode and simultaneous accesses

- **Question** — How do the CD boards resolve ADPCM-A addresses above 1 MiB, and what does a playing voice read when NEO-VOC/NEO-YSA switches PCM DRAM ownership to the CPU/DMA at a coincident fetch?
- **Why it matters** — Homebrew can use one half of PCM RAM for live playback while uploading the other. The exact fetch and DRAM ownership affect audible edges and the first samples after the exchange.
- **What the references say** — The [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html) documents 1 MiB contiguous samples within a bank (official). The [wiki DRAM page](https://wiki.neogeodev.org/index.php/DRAM) describes bus switching and one MiB of CD PCM RAM (single-source). Geolith gives the YM a direct RAM pointer with a bounds defect at exactly size. MAME maps precisely one MiB, and neither path provides a sub-slot collision oracle (single-source per model). `ref: Geolith@b165a0d:src/geo_ymfm.c:54-63`, `ref: Geolith@b165a0d:src/geo_cd.c:1391-1409,2010-2018`, `ref: MAME@7713cf7:src/mame/snk/neogeocd.cpp:449-458,976-979,1112-1116`.
- **How it could be settled** — Play a synthetic sample while updating known bytes in the active and inactive half. Vary start block bank bits and sweep 68000 writes plus bus request across the YM read strobe. Observe the DRAM controls and the YM's captured byte or DAC predictor step.
- **Current implementation choice** — Read one shared bounded 1 MiB array at the high-nibble step. Supply zero outside it. Let the NGCD board spec (`crates/top-core/src/ngcd/board.rs`) and ADR-0016 set upload permissions and ordering, with a latched byte for the low nibble.
