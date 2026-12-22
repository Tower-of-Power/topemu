---
system: ngcd
component: "Undefined VRAM offsets and video-port read lanes"
question: "Do upper offsets $8800–$FFFF alias fast VRAM, and which register byte lanes and read aliases drive the CD bus?"
impact: low
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0731 — Undefined VRAM offsets and video-port read lanes

- **Question** — Do upper offsets $8800–$FFFF alias fast VRAM, and which register byte lanes and read aliases drive the CD bus?
- **Why it matters** — The result is guest-visible through signed modulo, byte reads, and diagnostics probing the end of VRAM.
- **What the references say** — `ref: Geolith@b165a0df:src/geo_lspc.c:441-470` drops high writes and indexes outside storage for high reads. Its CD register decoder returns $FF on byte reads and implements upper word aliases, `ref: Geolith@b165a0df:src/geo_cd.c:1492-1518,1549-1557`. MAME masks the upper address to $87FF, `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:76-97`. NeoCD leaves upper word aliases unmapped and reads the high half on the even byte lane, `ref: neocd_libretro@b1e04c73:src/memory_video.cpp:13-59,123-129` (single-source per model, unknown on CD hardware). [SNK, Hardware p. 8](https://www.neogeodev.org/NG.pdf#page=10) documents the word ports (official).
- **How it could be settled** — Place different markers at $8000 and $87FF and access upper aliases directly and through modulo. Prime the 68000 bus with two distinct patterns and sample both lanes and all eight word ports.
- **Current implementation choice** — Retain Geolith's write bounds, modulo and CD port read policy. Use $FFFF for out-of-range word data reads. See §1 (`crates/top-lspc/src/lib.rs`).
