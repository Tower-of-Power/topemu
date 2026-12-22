---
system: ngcd
component: "CD sprite list and fix fetch deadlines"
question: "At which slots does each CD ASIC read SCB3, write the parity list, consume SCB1–4, and fetch a fix cell? Can CPU list writes change that line's pixels?"
impact: medium
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0732 — CD sprite list and fix fetch deadlines

- **Question** — At which slots does each CD ASIC read SCB3, write the parity list, consume SCB1–4, and fetch a fix cell? Can CPU list writes change that line's pixels?
- **Why it matters** — Raster changes and readback can distinguish two lines of staged fetches from an atomic line snapshot.
- **What the references say** — [Rendering logic](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273) proposes separate evaluation and render lines and an eight-pixel fix lead (single-source (NeoGeo Development Wiki)). Geolith builds sprites in one event two lines ahead and never drives list RAM, `ref: Geolith@b165a0df:src/geo_lspc.c:779-963,977-1040`. MAME publishes and reads parity lists, `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:293-314,462-526`. NeoCD publishes lists as it builds ahead, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:138-157` (single-source per model). CD slot-level behaviour is unknown.
- **How it could be settled** — Sweep timestamped SCB2/3/4, SCB1, and fix writes while recording scanlines with distinct pens. Poll list RAM while repeating the sweep with live list edits.
- **Current implementation choice** — Geolith preparation at N−2, output and fix at N, ordinary read/write list RAM. See §2.4 (`crates/top-lspc/src/lib.rs`).
