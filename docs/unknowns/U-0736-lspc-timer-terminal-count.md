---
system: ngcd
component: "Raster timer terminal count and reload races"
question: "On CD, does R expire after R or R+1 dot ticks, what do zero and $FFFFFFFF do, and is late assertion of VBlank reload effective immediately?"
impact: medium
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0736 — Raster timer terminal count and reload races

- **Question** — On CD, does R expire after R or R+1 dot ticks, what do zero and $FFFFFFFF do, and is late assertion of VBlank reload effective immediately?
- **Why it matters** — One-dot differences in repeat mode accumulate over a field. Counter parking and VBlank races can produce unexpected IRQs.
- **What the references say** — [SNK, Hardware pp. 5–7](https://www.neogeodev.org/NG.pdf#page=7) prescribes R=N−1 for a period of N dots and discourages zero (official). MAME uses 64-bit R+1, `ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:750-765`. NeoCD applies R+1 with maximum-value and overflow guards, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:46-97`. Geolith uses decrement-to-zero with unsigned wrap and reloads on a rising MODE bit 6 during the lower border, `ref: Geolith@b165a0df:src/geo.c:771-800`, `ref: Geolith@b165a0df:src/geo_lspc.c:483-505` (single-source per model). Exact CD terminal timing is unknown.
- **How it could be settled** — Compare pulses for R=0, 1, 2 and a long interval with repeat off and on. Enable the VBlank reload bit either side of the reload slot while leaving the low-word load bit clear. Timestamp both write strobes and IPL.
- **Current implementation choice** — Use Geolith's 32-bit counter and lower-border reload trigger. See §5.2 (`crates/top-lspc/src/lib.rs`).
