---
system: lynx
component: "Mikey palette"
question: "How many 16 MHz ticks after a `GREENn`/`BLUEREDn` write does the new colour appear on `D0–D3`, and can a write take effect between two nibbles of one byte?"
impact: medium
impact_note: "Mid-line and mid-frame raster palette splits"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2215 — Palette write visibility window relative to pixel transfer and DMA fetch

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

Exactly how many 16 MHz ticks after a CPU write to `GREEN0–F` (`$FDA0–$FDAF`) or `BLUERED0–F` (`$FDB0–$FDBF`) does the new 4-bit colour component appear on Mikey's LCD `D0–D3` pins, and can a write take effect between two pixels stored in the same framebuffer byte?

## Why it matters

Mid-line and mid-frame raster palette splits (used by commercial titles and demos to display more than 16 colours per frame) depend on whether palette lookup happens per pixel during the 12-tick LCD shift-out or earlier at DMA fetch / byte-pair granularity.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_inline.h:675–686`, `src/lcd_screen_inline.h:35–40,187–195`) stores the pen indices fetched by DMA in a 32-nibble double buffer and looks up the live `current_palette[pen]` on each 12-tick `DrawPixel()` step, so a palette write takes effect on the very next pixel (even between nibbles of a byte) and is decoupled from the earlier DMA fetch. Holani (`7871f5cc`: `src/mikey/display.rs:97–102`) similarly pops one pen nibble every 12 ticks and reads live `regs.get_argb_pen(pen)`. Felix (`f5a9cda3`: `libFelix/DisplayGenerator.cpp:78–143`) flushes buffered pixels before applying a colour write, but explicitly comments that its byte-pair doublet renderer (`TICKS_PER_BYTE = 24`) cannot alter a colour between the two nibbles of a byte. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1244–1273`) looks up the palette once per full scanline at HBlank. `lynx-video-timing.md` (`a920f011`: `lynx-video-timing.md:97–99`) states that Mikey reads the required pen and palette data shortly before placing each 4-bit value on `D0–D3`, without specifying the exact internal pipeline latency in 16 MHz ticks.

## How it could be settled

A Lynx I and Lynx II test ROM that performs timed `GREENn`/`BLUEREDn` writes sweeping across a 12-tick pixel boundary during active transfer while capturing `D0–D3`, `CLK1–CLK3`, and the CPU write strobe on a logic analyzer.

## Current implementation choice

Gearlynx's model (corroborated by Holani on per-pixel 12-tick lookup): palette writes update the live 16-entry RGB444 lookup table immediately with zero extra pipeline delay, and each pixel samples `current_palette[pen]` at its 12-tick transfer instant rather than at DMA fetch time.
