---
system: neogeo
component: "LSPC2 PAL"
question: "What are the PAL timing, flag polarity, timer-stop window and border behaviour of the LSPC2-A2 when its PAL pin is set at reset?"
impact: low
impact_note: "PAL AES timer and interrupt timing"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2469 — LSPC2 PAL

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

What are the PAL timing, flag polarity, timer-stop window and border behaviour of the LSPC2-A2 when its PAL pin is set at reset?

## Why it matters

The `aes-pal` board exposes the two extra borders. Software that uses raster interrupts can depend on the exact timer-stop and reload phases.

## What the references say

Die-traced LSPC2-A2 models (`NeoGeoFPGA-sim@c08fb1fb`: `Video/videosync.v`, `Video/lspc_regs.v`, `Video/timer.v`, `Video/autoanim.v`, `System/irq.v`; and `NeoGeo_MiSTer@ffaab14c`: `rtl/video/videosync.v`, `rtl/video/lspc_regs.v`, `rtl/video/lspc_timer.v`) agree on the following (note the MiSTer rewrite derives from `NeoGeoFPGA-sim`, so their agreement is one die-traced lineage, corroborated where noted by the wiki):

- **Vertical counter and total lines:** `RASTERC` reloads to `$0C8` (200) and counts through `$1FF` (511) for **312 lines** in PAL (`VMODE = 1`), versus `$0F8..=$1FF` (264 lines) in NTSC (`VMODE = 0`).
- **Active window and VBlank:** In PAL, `BNKB = RASTERC[8]` and `BNK = ~RASTERC[8]`. Vertical blank covers `$0C8..=$0FF` (56 lines); active display covers `$100..=$1FF` (256 lines: 16 top border, 224 main, 16 bottom border, matching wiki `Frame_size` / `Display_timing`).
- **PAL flag polarity:** `REG_LSPCMODE` (`$3C0006`) bit 3 reads `VMODE` directly (`0` = NTSC, `1` = PAL), matching Geolith and the wiki. SNK's manual reverses it.
- **`REG_TIMERSTOP` (`$3C000E` bit 0) discrepancy:** The wiki (`Memory_mapped_registers`, oldid 9288) describes stopping the timer during "the first and last 16 lines (32 total)". The die-traced gate equation pauses the 32-bit dot timer whenever `VMODE = 1`, bit 0 is latched to `1`, `RASTERC[8] = 0`, and `RASTERC[5:4] != 00`, which is **`$0D0..=$0FF` (48 lines = 18,432 dots)** — leaving `312 - 48 = 264` active timer lines (101,376 dots), matching an NTSC field.
- **`VSYNC`, `VBlank` IRQ, and `MODE` bit 6 reload edge phase:** `VSYNC` is gated from `RASTERC[8]`, `RASTERC[5]` and `RASTERC[4:3]` through two flip-flops, placing an 8-line pulse around `$0D8..=$0DF`; the exact single-line edge phase depends on reset `FLIP` polarity. `BNK` rises and `BNKB` falls at `$1FF -> $0C8` (driving `VBlank` IRQ and `MODE` bit 6 timer reload), and `RASTERC[8]` rises at `$0FF -> $100` (clocking auto-animation). Exact sub-line timing against CPU strobes has not been captured on real PAL hardware.

MAME models NTSC only and Geolith has no PAL timing.

## How it could be settled

A hardware capture on a PAL AES confirming: (1) whether `REG_TIMERSTOP` pauses for 48 lines (`$0D0..=$0FF`) or 32 lines, (2) the exact `VSYNC` line edges, (3) sub-line phase of the `VBlank` IRQ, `MODE` bit 6 reload, and auto-animation tick, and (4) `LSPCMODE` bit 3 polarity against SNK's manual.

## Current implementation choice

`BoardVariant::AesPal` selects `TvStandard::Pal` and the die-traced LSPC2-A2 model (`$0C8..=$1FF` = 312 lines, 320×256 active `$100..=$1FF`, `LSPCMODE` bit 3 = `1`, `REG_TIMERSTOP` 48-line window `$0D0..=$0FF`, field cut at `$0C8`). `REG_TIMERSTOP` bit 0 is saved on both standards in `LSPC` v2 (`schemas/shared.lock`) with automatic migration from v1 (`timer_stop = false`). Booting this variant establishes no new hardware evidence for the disputed edges.
