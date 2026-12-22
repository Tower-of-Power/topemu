---
system: ngcd
component: "CD sprite range, zero filler and undocumented heights"
question: "Which endpoint of the sprite index range is eligible on CD, how is entry zero used for list fill, and how do heights 0 and 34–63 affect list membership and sprite fetch?"
impact: medium
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0733 — CD sprite range, zero filler and undocumented heights

- **Question** — Which endpoint of the sprite index range is eligible on CD, how is entry zero used for list fill, and how do heights 0 and 34–63 affect list membership and sprite fetch?
- **Why it matters** — A visually invisible entry can consume one of the 96 slots and hide a later entry. Incorrect large heights change the output of the shrink lookup.
- **What the references say** — [SNK, Hardware p. 18](https://www.neogeodev.org/NG.pdf#page=20) lists 1–380 (official) and [Rendering logic](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273) treats zero as a filler (single-source (NeoGeo Development Wiki)). `ref: Geolith@b165a0df:src/geo_lspc.c:790-858` covers 1–381, skips height zero and folds height 33 only. `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:277-279,351-371,462-508` covers 0–380, skips zero-height entries in evaluation but may draw sprite zero from the list, and folds heights above 32. `ref: neocd_libretro@b1e04c73:src/video.cpp:346-411,723-745` covers 1–381, skips height zero and folds height 33 only (single-source per model). The CD cases are unknown.
- **How it could be settled** — Give indices 0, 380, 381 and 382 distinct markers. Vary height 0, 32, 33, 34 and 63 and move each marker between the 96th and 97th eligible slots. Inspect output and both list areas.
- **Current implementation choice** — Geolith's 1–381 walk, height-zero skip, and height-33-only fold. See §2 (`crates/top-lspc/src/lib.rs`).
