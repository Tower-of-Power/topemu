---
system: ngcd
component: "ADPCM-B pins on CD"
question: "What happens electrically on the PAD, PA, PMPX and /POE pins of the discrete OPNB on CD boards? Are any pulled or tied, and what do YSA/YSA2 feed to their integrated equivalent after Start?"
impact: low
impact_note: "no B playback on CD"
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0749 — Neo Geo CD unused ADPCM-B bus

- **Question** — What happens electrically on the PAD, PA, PMPX and /POE pins of the discrete OPNB on CD boards? Are any pulled or tied, and what do YSA/YSA2 feed to their integrated equivalent after Start?
- **Why it matters** — The CD board has no B sample storage, but a guest probe can still write the chip's registers and may see a B end flag or DAC activity from the unpopulated path.
- **What the references say** — The [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html) assigns a separate read interface to B (official). The [wiki](https://wiki.neogeodev.org/index.php/ADPCM) and archived project notes CD notes describe A-only playback (single-source per board report). MAME maps PCM RAM in space A only, whereas Geolith and FBNeo alias it into B (single-source per model). The [NEO-VOC](https://wiki.neogeodev.org/index.php/NEO-VOC), [NEO-YSA](https://wiki.neogeodev.org/index.php/NEO-YSA) and [NEO-YSA2](https://wiki.neogeodev.org/index.php/NEO-YSA2) pages lack a matching pin-termination description. No electrical answer emerged from these sources. `ref: MAME@7713cf7:src/mame/snk/neogeocd.cpp:976-979,1112-1116`, `ref: Geolith@b165a0d:src/geo_cd.c:2010-2018`, `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:4283-4287`.
- **How it could be settled** — Trace the discrete motherboard pins to the NEO-VOC, passives and rails with power off, then capture /POE and data during a synthetic B start. On integrated boards, observe status and DAC with distinct known A data, B pan and start parameters while A stays idle.
- **Current implementation choice** — Document writes as chip-side controls with no B sample RAM. B playback, pin values and B-start end-flag transitions are outside the CD implementation contract.
