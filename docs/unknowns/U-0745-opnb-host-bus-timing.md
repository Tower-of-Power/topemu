---
system: ngcd
component: "OPNB host bus timing"
question: "Which address/data strobes are ignored, deferred or overwritten inside Yamaha's wait windows, when does busy assert and expire relative to a strobe, and what resets the address and busy latches? Which Z80 low-byte aliases select the chip on each CD motherboard?"
impact: medium
filed_from: "YM2610 spec (the OPNB spec (`crates/top-opnb/src/lib.rs`), crates/top-opnb/src/lib.rs) on 2026-12-11"
---
# U-0745 — OPNB write acceptance, busy and reset

- **Question** — Which address/data strobes are ignored, deferred or overwritten inside Yamaha's wait windows, when does busy assert and expire relative to a strobe, and what resets the address and busy latches? Which Z80 low-byte aliases select the chip on each CD motherboard?
- **Why it matters** — Fast streamers and short fixed-delay sound drivers can disagree on accepted writes or poll loops. Low-byte aliasing can address a different device.
- **What the references say** — The [Yamaha manual](https://www.ajworld.net/neogeodev/ym2610am_en.html) “Functional Overview (1)” gives minimum waits of 17 and 83 input clocks (official). Geolith accepts matched writes without busy gating and adds nominal 192-clock busy increments, retiring busy in 144-clock quanta. Its chip reset retains the selected address and wrapper busy countdown. MAME replaces the busy deadline and evaluates it at access time. Geolith, neocd_libretro and MAME select exact low bytes $04–$07. The [Z80 port map](https://wiki.neogeodev.org/index.php/Z80_port_map) gives a wider mask for the peripheral select. Single-source differences in `ref: Geolith@b165a0d:src/geo_z80.c:151-160,198-208`, `ref: Geolith@b165a0d:src/geo_ymfm.c:77-107,124-127`, `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:793-804,898-1017`, `ref: MAME@7713cf7:src/devices/sound/ymfm_mame.h:81-118`, `ref: MAME@7713cf7:src/mame/snk/neogeocd.cpp:961-968` and `ref: neocd_libretro@b1e04c7:src/z80intf.cpp:8-53`.
- **How it could be settled** — Probe chip select, /WR, A0/A1, data and master clock on a discrete board. Sweep strobe gaps across 17/83/192 clocks and the FM update phase. Use SSG readback and native FM output as independent detectors. Read aliases and repeat immediately before and after the board's Z80/YM reset.
- **Current implementation choice** — Adopt the exact Geolith low-byte map, matched write acceptance and busy countdown. Use the ADR-0016 tie order and distinguish that choice from the documented safe write spacing.
