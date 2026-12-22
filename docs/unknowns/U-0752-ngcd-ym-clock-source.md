---
system: ngcd
component: "YM2610 clock source"
question: "Is the physical YM input nominal 8 MHz across front, top and CDZ boards, or does it follow the board master or a separate oscillator with a distinct value?"
impact: high
impact_note: audio pitch and timing
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0752 — Neo Geo CD sound clock by board

- **Question** — Is the physical YM input nominal 8 MHz across front, top and CDZ boards, or does it follow the board master or a separate oscillator with a distinct value?
- **Why it matters** — The choice changes FM pitch, fixed-rate ADPCM duration, timer periods and synchronization with the Z80 and video.
- **What the references say** — The [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html) gives 8 MHz nominal (official). The desk's CD notes, MAME and neocd_libretro use 8 MHz, with different assumptions about the master. Geolith's relative divider is master/3 and its reported field rate implies 8.055943 MHz. The [wiki clock page](https://wiki.neogeodev.org/index.php/Clock) gives the precise oscillator difference between MVS and AES while leaving CD distribution open. The desk audio section records the nominal divider calculation without a board-identified clock trace. Single-source per board model. `ref: MAME@7713cf7:src/mame/snk/neogeo.h:32-36`, `ref: neocd_libretro@b1e04c7:src/audio.cpp:20-38`, `ref: Geolith@b165a0d:src/geo.c:48-54,800-826`, `ref: Geolith@b165a0d:src/geo.h:68-69`.
- **How it could be settled** — Measure the YM and Z80 clocks and field sync at the same time on a front loader, early and late top loader and CDZ. Where the Yamaha core is integrated, use serial hold strobes and timer expiry over many periods to infer the effective input.
- **Current implementation choice** — Use the exact nominal 8 MHz periods until the system profiles and clock relationships are pinned in ADR-0016. Keep CD-DA at 44,100 Hz.
