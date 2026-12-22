---
system: ngcd
component: "ADPCM-A flags and restart"
question: "Can unmask expose an EOS reached while masked? Does an old EOS inhibit a new start? What are the reset pan/level defaults, and on which voice slot do dump, restart and terminal silence enter the DAC sum?"
impact: medium
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0748 — ADPCM-A masked EOS and voice restart

- **Question** — Can unmask expose an EOS reached while masked? Does an old EOS inhibit a new start? What are the reset pan/level defaults, and on which voice slot do dump, restart and terminal silence enter the DAC sum?
- **Why it matters** — Z80 sound drivers use flags to start another sample or loop, including the owner's FMV and Hong Kong 97 paths.
- **What the references say** — Yamaha gives a clear/mask then enable sequence and lists pan/level reset zero (official). Geolith latches EOS independently and masks on read. It restarts with a pending flag and initializes voice controls to $DF. The neocd_libretro/FBNeo models mask at latch time, as does the die-derived YM2608-LLE model. The [wiki ADPCM page](https://wiki.neogeodev.org/index.php/ADPCM) claims a pending EOS also inhibits sound. Exact divergent behaviours are single-source per model. [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html), `ref: Geolith@b165a0d:src/ymfm/ymfm_adpcm.c:82-89,174-237`, `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:936-940,1024-1031`, `ref: neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:2280-2289,3163-3177`, `ref: FBNeo@c6e0c69:src/burn/snd/fm.c:2754-2764,4233-4245`, `ref: YM2608-LLE@7a2aca7:fmopna_impl.c:5578-5606`.
- **How it could be settled** — Play distinct generated 256-byte samples with mask toggled before/after EOS and observe $06 and serial audio. Test a new start while the old status is still set, and again while playing. Probe a master-only level write after reset to establish the default voice controls.
- **Current implementation choice** — Geolith's inclusive final block, pending masked EOS, restart and reset preset. Model every voice's sample phase explicitly enough to reproduce the selected digital baseline.
