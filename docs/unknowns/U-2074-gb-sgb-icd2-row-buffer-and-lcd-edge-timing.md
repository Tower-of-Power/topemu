---
system: gb
component: "Super Game Boy (ICD2)"
question: "At which GB LCD pin edges (`CPG`/`CP`/`CPL`/`FR`) do ICD2 row counters and the ring-buffer write bank step, how are `x >= 160` and mid-frame `LCDC.7 = 0` handled, and what occurs on same-bank `$7800` read/write hazards?"
impact: medium
impact_note: "`#951` pixel stream and `#953` row-buffer DMA timing"
filed_from: "[Super Game Boy (ICD2) spec](../../crates/top-core/src/gb/sgb.rs) (issue #780) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2074 — ICD2 row-buffer LCD sync edges, >160 pixel overflow, and same-bank $7800 hazards

- System — `gb`
- Impact — medium
- Source keys and contract — Super Game Boy (ICD2) specification (`crates/top-core/src/gb/sgb.rs`), R-SGB #780, M-GB epic #742, ADR-0025 §9

## Question

On real ICD2 hardware, (1) at which exact GB LCD interface pin edges (`CPG`, `CP`, `CPL`, `FR`, `LD0`, `LD1`) do the horizontal pixel counter, vertical scanline counter, and ring-buffer write bank step or reset; (2) what happens if more than 160 pixel clocks occur on a scanline or if `LCDC.7` turns off mid-frame; and (3) what does an SNES read of `$7800–$780F` return when targeting the same row bank that the GB PPU is actively writing, or when reading offsets `320..511` after reset vs after a completed row?

## Why it matters

Both `#951` (GB-side timestamped shade/row-latch stream) and `#953` (SNES-side 4×512 row ring buffer and DMA transfer) depend on exact row-completion edges, LCD-off screen-freeze timing, and consistent readout behavior across splits and restores.

## What the references say

`ares` (`f14ca4059b`, `ares/sfc/coprocessor/icd/interface.cpp:1-20`, `io.cpp:27-31`, `ares/gb/ppu/ppu.cpp:150-157`, `ares/gb/ppu/dmg.cpp:87-90`) triggers horizontal reset on mode-0 exit (clearing the pixel counter, incrementing the scanline counter, and advancing the write bank modulo 4 when `(scanline & 7) == 0`), triggers vertical reset on mode-1 exit (clearing pixel and scanline counters while leaving the write bank intact), drops pixels with `x >= 160` (noted as unverified), initializes all `4 × 512` buffer bytes to `$FF`, shifts pixels into `bank * 512 + (x / 8) * 16 + (scanline & 7) * 2`, and wraps the 9-bit read pointer at 512 (single-source (ares)). `SameBoy` (`ea667ad79a`, `Core/display.c:755-795,2147-2148,2247-2248`) exposes external-host pixel and horizontal/vertical reset callbacks at line/frame ends while explicitly marking the exact horizontal/vertical reset timing as unverified. `Fullsnes` confirms 320 valid bytes per row with reads 320..511 returning `$FF` and wrapping at 512, while `Pan Docs` (`728441ad54`, `SGB_Command_System.md:27-29`) notes that turning the GB LCD off causes the SGB to freeze the last frame automatically. None of the references verify live same-bank SNES read vs GB write arbitration.

## How it could be settled

Use a logic analyser on the GB-to-ICD2 LCD pins (`CPG`, `CP`, `CPL`, `FR`, `LD0`, `LD1`) paired with an SNES-side `$6000`/`$7800` polling routine during active scanlines, mid-frame `LCDC.7 = 0` disables, and intentional same-bank DMA reads.

## Current implementation choice

Adopt `ares`'s 4×512-byte ring buffer layout (320 active bytes + `$FF` in offsets 320..511, 9-bit wrapping read pointer, `x >= 160` ignored, write bank advancing every 8 lines) and ADR-0025 §9's timestamped shade, row-latch, and explicit blanking stream from the GB PPU.
