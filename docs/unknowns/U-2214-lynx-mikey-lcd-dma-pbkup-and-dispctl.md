---
system: lynx
component: "Mikey LCD DMA / PBKUP / DISPCTL"
question: "What are the exact LCD DMA burst offset/duration, `PBKUP` low/high failure mechanism, and `DISPCTL` `COLOR`/`FOURBIT`/mid-line `FLIP` silicon semantics?"
impact: high
impact_note: "Raster effects racing DMA, custom refresh rates, and screen flip"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2214 — LCD DMA burst timing, PBKUP failure bounds, and DISPCTL mode bits

- System — `lynx`
- Impact — high
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What are the exact cycle-accurate start offset and duration of each 8-byte LCD DMA burst relative to the 192-tick display group, what physical mechanism causes LCD blanking or desync when `PBKUP` is set outside its usable window, and what do `DISPCTL` bit 3 (`COLOR`), bit 2 (`FOURBIT`), and mid-line changes to bit 1 (`FLIP`) or bit 0 (`DMA_ENABLE`) do on real Mikey silicon?

## Why it matters

Raster-effect code racing LCD DMA (`lynx-video-timing.md`), custom refresh-rate setups (`refresh-rate.lnx`), left-handed screen flip (`DISPCTL.1`), and DMA-off blanking (`DISPCTL.0 = 0`) rely on exact DMA burst timing and control-bit semantics.

## What the references say

Gearlynx (`29d44b80`: `src/lcd_screen.h:97–100`, `src/lcd_screen_inline.h:26–198`, `src/mikey.cpp:829–901`) uses published Lynx II 100 MHz DSLogic captures (`tests/logic-analyzer/lynx2-mikey-refresh_rate-*.dsl`) to establish the 1920-tick active window at the end of the line (`rendering_offset = max(0, line_cycles - 1920)`), ten 192-tick groups, 12-tick pixel spacing, one-off line-0 fetch at Timer 0 borrow, and subsequent bursts starting at `rendering_offset + 12` (every 192 ticks) costing `28` bus cycles each, while noting (`lynx-video-timing.md:148–153`) that `PBKUP` positions the `P4/H` pin on a 60-tick grid without shifting the 1920-tick DMA/pixel window, and that Gearlynx does not emulate the low/high `PBKUP` physical LCD desync/blackout or `DISPCTL[3:2]` (`COLOR`/`FOURBIT`). Felix (`f5a9cda3`: `libFelix/DisplayGenerator.cpp:15–70`, `libFelix/Core.cpp:207–210`) derives `mDMAOffset` directly from `PBKUP`, charges `6 * 4 + 2 * 5 = 34` ticks (with page mode) per 8-byte DMA burst, and leaves `DISPCTL` `COLOR` and `FLIP` unimplemented (`TODO`). Holani (`7871f5cc`: `src/consts.rs:40–44`, `src/mikey/display.rs:73–76`, `src/mikey/mod.rs:104–107,230–248`) also charges `28` ticks per 8-byte burst every `192` ticks, computes `hsync_delay = (PBKUP + 1) * 60 - 1920`, and latches `FLIP` only at VSync rather than per DMA burst. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1244–1273`) renders whole lines at HBlank with no burst timing and ignores `DISPCTL[3,2,0]`.

## How it could be settled

Inspecting `CAS`/`RAS`/`D0–D3`/`P1–P4` timing across DSLogic captures with `DISPCTL` bits `3..0` varied (including mid-line toggles of `FLIP` and `DMA_ENABLE` and `PBKUP` boundary sweeps) on both Lynx I and Lynx II.

## Current implementation choice

Gearlynx's model: 1920-tick active window at the end of each visible line, one-off line-0 fetch at visible line 0 start (`dispadr_latch`, or `dispadr_latch | 3` when `DISPCTL.1 = 1`), 10 bursts of 8 bytes starting at `rendering_offset + 12` every 192 ticks costing `28` cycles each, `DISPCTL.0` gating RAM fetches (zeroing the pen buffer when disabled), `DISPCTL.1` checked per burst for reverse address/nibble order, and `PBKUP` stored without shifting pixel transfer timing.
