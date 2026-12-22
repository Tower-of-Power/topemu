---
system: ngcd
component: "CD video gate blanking and buffer recovery"
question: "What is driven while video or one layer is disabled, which bits decode, and which queued sprite pixels survive disable and re-enable on CD?"
impact: low
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0738 — CD video gate blanking and buffer recovery

- **Question** — What is driven while video or one layer is disabled, which bits decode, and which queued sprite pixels survive disable and re-enable on CD?
- **Why it matters** — Uploads and loading-screen transitions can expose black, backdrop, or stale lines.
- **What the references say** — [Registers](https://wiki.neogeodev.org/index.php/Memory_mapped_registers#Video_2) gives the zero/one controls (single-source (NeoGeo Development Wiki)). Geolith freezes rendering on global disable and stops swapping sprite buffers on sprite disable, `ref: Geolith@b165a0df:src/geo_lspc.c:339-352,961-994`. NeoCD blacks output and tracks pending sprite lines, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`. MAME draws according to the bus-request flags, `ref: MAME@7713cf71:src/mame/snk/neogeocd.cpp:1070-1079` (single-source per model). The blank and recovery sequence on silicon is unknown.
- **How it could be settled** — Enable two layers with distinct pens, toggle each gate independently using $00, $01 and $80 at several dots within a line, and capture sync and the next four RGB lines.
- **Current implementation choice** — Geolith gate comparators, whole-line samples and retained sprite buffers. See §6 (`crates/top-lspc/src/lib.rs`).
