---
system: ngcd
component: "CD graphics ownership during CPU and DMA upload"
question: "When does video lose or regain graphics RAM, are DMA and CPU transfers gated identically, and what do release aliases and outlying sprite bank values select?"
impact: high
impact_note: upload and streaming
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0737 — CD graphics ownership during CPU and DMA upload

- **Question** — When does video lose or regain graphics RAM, are DMA and CPU transfers gated identically, and what do release aliases and outlying sprite bank values select?
- **Why it matters** — Native-tile streaming and transfers that cross a visible line reveal stale graphics, layer dropouts or lost writes.
- **What the references say** — [Graphics pipeline](https://wiki.neogeodev.org/index.php/Graphics_pipeline) describes switching RAM between video and CPU (single-source (NeoGeo Development Wiki)). MAME hides a layer during its bus request, `ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:278-315,1070-1079`, as does FBNeo through slot selection, `ref: FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3450-3495`. NeoCD's report of sprite disappearance, unstable released-bus reads and a possible fifth bank lacks a named board and capture, `ref: neocd_libretro@b1e04c73:src/memory_cdintf.cpp:13-21` (single-source (neocd_libretro)). Geolith checks the request for CPU access while DMA and video bypass that check, `ref: Geolith@b165a0df:src/geo_cd.c:651-736,1112-1147,1207-1209,1290-1425`, `ref: Geolith@b165a0df:src/geo_lspc.c:977-994` (single-source (Geolith)). The physical hand-off window is unknown.
- **How it could be settled** — Put stable patterns on both layers, request each bus independently in mid-line, and capture pixels across request and release. Issue matched CPU and DMA transfers with request clear and set, then read back the stores. Exercise the alternate release and bank values 4–7.
- **Current implementation choice** — Geolith CPU gating and DMA destination resolution, independent layer/display gates, bank modulo four. See §6 (`crates/top-lspc/src/lib.rs`).
