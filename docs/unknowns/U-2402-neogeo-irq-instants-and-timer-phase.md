---
system: neogeo
component: "Interrupt instants and raster timer phase"
question: "At which master clock after the rising edge of /HSYNC is the VBlank request set, what is the exact period of the raster timer (reload value or reload plus one dots),..."
impact: high
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2402 — Interrupt instants and raster timer phase

- System — `neogeo`
- Impact — high
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

At which master clock after the rising edge of /HSYNC is the VBlank request set, what is the exact period of the raster timer (reload value or reload plus one dots), what phase does the reload at the VBlank point have, and how do the references' line numbers map to the physical line?

## Why it matters

Raster effects, the BIOS's frame loop and every game that waits on the timer depend on the one-dot and one-line difference. A one-dot error is visible as a shifted split.

## What the references say

MAME states that /VBLANK falls 56 master clocks after the rising edge of /HSYNC on line 224 and that the request flop sets two clocks later, 58 in total (`neogeo.h:40`), and reloads the timer at 1,146 clocks after the line start (`mame@7713cf71:src/mame/snk/neogeo.cpp:752,859,873`). Its timer fires after the reload value plus one dots (`mame@7713cf71:src/mame/snk/neogeo.cpp:760-765`). Geolith requests VBlank at 29 CPU cycles (58 clocks) into the corresponding line and reloads at cycle 573 (1,146 clocks), with its line-phase placements described as arbitrary or an educated guess (`Geolith@b165a0df:src/geo_lspc.c:1017-1036`), and counts the timer down from the reload value to zero (`Geolith@b165a0df:src/geo.c:772-800`). FBNeo adds eight to its position and converts to its own scale (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2474`). The line numbering of MAME (screen line 240 as the VBlank line) and Geolith differ by an offset of eight lines in their status counters; the line mapping between the two is not exact, because Geolith advances its line counter late in the previous line. `consensus` on 58 and 1,146, `single-source` per emulator on the reload-plus-one.

## How it could be settled

A test ROM that programs the timer with small reload values (0, 1, 2) and counts dots between a known raster position and the interrupt, with the status register read as the clock; a logic-analyser capture of /VBLANK against /HSYNC on a console.

## Current implementation choice

VBlank request 58 master clocks after the line-224 start; reload point 1,146; the timer period follows Geolith (reload value in dots) per plan D1 for the shared chip.
