---
system: snes
component: "5A22 HVBJOY & PAL"
question: "What are the exact HBlank set/clear master clocks for $4212.6, and how are dots stretched on PAL interlaced odd-field scanline 311 (1,368 clocks)?"
impact: low
impact_note: "tight HBlank polling loops and PAL interlaced scanline-311 IRQs."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1511 — 5A22 `HVBJOY` (`$4212.6`) HBlank exact edge and PAL 1,368-clock interlaced scanline dot stretch

- System — `snes`
- Impact — low
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) At which exact master-clock edges within a scanline does `HVBJOY` bit 6 (`$4212.6`, HBlank flag) clear near `hClock = 0..4` and set near `hClock = 1096..1100`? (2) On PAL interlaced odd fields, scanline `311` is `1,368` master clocks long (`+4` clocks vs standard `1,364`): which PPU dot(s) are stretched or added, and how does the 5A22 internal `_hCounter` behave across those extra 4 clocks?

## Why it matters

Tight HBlank polling loops (`BIT $4212` / `BVC` / `BVS`) sample bit 6 at 6-clock intervals around `H = 4` and `H = 1096`. PAL interlaced software scheduling H/V IRQs on scanline `311` observes the extra 4-clock tick.

## What the references say

- **`HVBJOY.6` edges:** Mesen2 (`20ba206cef5b`: `Core/SNES/InternalRegisters.cpp:178,240`) clears bit 6 when `hClock >= 4 && hClock <= 1096` (i.e. HBlank = `hClock < 4 || hClock > 1096`, with an explicit `//TODO TIMING (set/clear timing)` comment). `ares` (`f14ca4059b78`: `ares/sfc/cpu/io.cpp:36`) sets bit 6 when `hcounter() <= 2 || hcounter() >= 1096` (a 2-clock difference at the end-of-active boundary `hClock == 1096`!).
- **PAL 1,368-clock scanline:** `ares` (`ares/sfc/ppu/counter/inline.hpp:39,64`) adds `+4` master clocks on PAL interlaced odd field line `311`, and explicitly comments: `"it is not known what happens for PAL 1368 clock scanlines."` Mesen2 (`Core/SNES/SnesPpu.cpp:414`) only special-cases the NTSC 1,360-clock short line (`240`) and keeps PAL scanlines at `1,364`.

## How it could be settled

A real-SNES timing probe sweeping `LDA $4212` across `hClock = 0..16` and `1088..1112` on NTSC and PAL consoles, plus a PAL interlaced scanline-311 H-counter latch (`$2137`/`$213C`) and H-IRQ sweep across `HTIME = 335..342`.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`) for `HVBJOY.6` (`hClock < 4 || hClock > 1096`), while documenting PAL's `1,368`-clock interlaced line `311` so the M-SNES ADR (#869) and PPU spec (#808) align on one scanline-period table.
