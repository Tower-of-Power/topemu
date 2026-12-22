---
system: ngcd
component: "CD raster counter, VBlank and animation phase"
question: "Where do CD ASICs step the readable V count, update animation phase and latch VBlank and its timer reload relative to /HSYNC and blanking?"
impact: high
impact_note: shifts the boot trace
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0735 — CD raster counter, VBlank and animation phase

- **Question** — Where do CD ASICs step the readable V count, update animation phase and latch VBlank and its timer reload relative to /HSYNC and blanking?
- **Why it matters** — Polling and timed updates may choose different lines. A one-line IRQ offset changes both the boot trace and raster effects.
- **What the references say** — `ref: Geolith@b165a0df:src/geo_lspc.c:1017-1046` uses slots 29, 573 and 712 at different line numbers. `ref: MAME@7713cf71:src/mame/snk/neogeo.h:38-40`, `ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:750-752,838-859` and `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:136-158` place IRQ and reload on the first lower-border line and animation at VSync. NeoCD advances animation at VBlank, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:25-43` (single-source per model). The CD edge alignment is unknown.
- **How it could be settled** — Trigger on /HSYNC and VBlank while sampling MODE reads, CPU IRQ pins, and a one-dot timer reload marker. Repeat at field rollover and across animation ticks on named CD boards. Measure the VBlank IRQ line first: Geolith raises it on V=$1F1 while MAME, NeoCD and SNK use V=$1F0, and the difference shifts the boot trace.
- **Current implementation choice** — Use Geolith's slots in §5.2 (`crates/top-lspc/src/lib.rs`) and settle simultaneous-event ordering in ADR-0016.
