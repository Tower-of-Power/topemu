---
system: snes
component: "Super FX `PLOT` dither/transparency"
question: "Does `PLOT` check transparency before or after dithering, and does 2bpp transparency mask `COLR` with `$03` or `$0F`?"
impact: medium
impact_note: "dithered translucent pixels and 2bpp plots with high bits set."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3027 — Super FX PLOT transparency-vs-dither ordering and 2bpp mask

- System — `snes`
- Impact — medium
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

When `POR.0 == 0` (transparency active) and `POR.1 == 1` (dither enabled), does `PLOT` test transparency against raw `COLR` before dithering or against the dithered nibble after selecting by `(x ^ y) & 1`, and in 2bpp mode (`SCMR.MD == 0`) does the transparency check mask `COLR` with `$03` or `$0F`?

## Why it matters

Dithered 4bpp polygons with one transparent nibble (e.g. `COLR = $05` or `$50`) and 2bpp plots with upper color bits set (e.g. `COLR = $04`) either plot or skip pixels depending on which rule hardware implements.

## What the references say

Three distinct rules exist across the references:
- Mesen2 (`Gsu.Instructions.cpp:646–670`) tests transparency *before* dithering on raw `COLR`, using `(COLR & $03) == 0` in 2bpp, `(COLR & $0F) == 0` in 4bpp, and `(COLR & $0F) == 0` (if `FreezeHigh`) or `COLR == 0` in 8bpp.
- ares and bsnes v115 (`core.cpp:11–28`) also test transparency *before* dithering on raw `COLR`, but test `(COLR & $0F) == 0` for both 2bpp and 4bpp.
- MAME 0.289 (`superfx.cpp:173–209`) and FXPAK v1.12.0 (`gsu.v:1954–1962,2100`) apply dithering *first* and then test transparency on the dithered color (MAME using `& $0F` for non-8bpp).

## How it could be settled

Run a GSU test ROM on real hardware plotting `COLR = $05` and `$50` across adjacent `(x, y)` parities with `POR = $02` (dither on, transparent on) in 4bpp, and plotting `COLR = $04` with `POR = $00` in 2bpp, then inspect Game Pak RAM after `RPIX`.

## Current implementation choice

Follow Mesen2 (pre-dither transparency check, with 2bpp masking `$03` and 4bpp masking `$0F`) (`crates/top-core/src/snes/chips/superfx.rs`, §6).
