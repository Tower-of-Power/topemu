---
system: ngcd
component: "CD PAL flag, aperture and timer gating"
question: "Which CD boards generate the extended PAL raster, which value does MODE bit 3 report, and which lines pause the raster timer when TIMERSTOP is set?"
impact: low
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0739 — CD PAL flag, aperture and timer gating

- **Question** — Which CD boards generate the extended PAL raster, which value does MODE bit 3 report, and which lines pause the raster timer when TIMERSTOP is set?
- **Why it matters** — Firmware region and electrical display timing may be independent. Raster and IRQ cadence enter machine identity.
- **What the references say** — [SNK, Hardware pp. 2 and 7](https://www.neogeodev.org/NG.pdf#page=9) documents hardware PAL selection for LSPC2, 32 extra active plus 16 extra blank lines, and the timer pause, with bit 3 polarity opposite the [register wiki](https://wiki.neogeodev.org/index.php/Memory_mapped_registers#Video_registers) (official and single-source (NeoGeo Development Wiki), respectively). `ref: Geolith@b165a0df:src/geo_lspc.c:472-481` and `ref: Geolith@b165a0df:src/geo_cd.c:1712-1721` give NTSC status and ignore TIMERSTOP (single-source (Geolith)). CD board rows, polarity and pause window are unknown.
- **How it could be settled** — Capture RGB sync and timer output on an identified PAL CD PCB, read MODE bit 3, and measure repeated IRQ intervals across the upper and lower borders with TIMERSTOP clear and set.
- **Current implementation choice** — Use the NTSC contract for the demo. Resolve measured PAL profiles through the NGCD board spec (`crates/top-core/src/ngcd/board.rs`) and ADR-0016. See §5.1 (`crates/top-lspc/src/lib.rs`).
