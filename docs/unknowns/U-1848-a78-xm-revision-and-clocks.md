---
system: a7800
component: "XM registers and clocks"
question: "Which register map and sound clocks does a real XM have?"
impact: high
impact_note: "read the XM schematic or CPLD equations from the maker."
filed_from: "[HSC and XM specification](../../crates/top-core/src/a7800/expansion.rs) (issue #594) on 2026-12-21"
---
# U-1848 — XM register map revision and sound clocks

- System: `a7800`
- Component: XM registers and clocks
- Impact: **high**

## Question

Which control-register map do shipped XM boards use, do they forward a second POKEY address, and what clocks the POKEY and YM2151 on NTSC and PAL consoles?

## Why it matters

Homebrew that uses XM RAM or sound works only with the map its board has; a wrong clock detunes PAL music.

## What the references say

- A7800@4dbf85ea `xm.cpp:4–212`: five registers, pages for CPU and MARIA, `$0450–$047F` not forwarded to the game cart, POKEY 1,789,772 Hz and YM2151 twice that on either region (`single-source`, medium).
- MAME@492ba87b `xboard.cpp:136–231`: one register, 16 KiB window, `$84` latches the YM2151 on, `$0460–$046F` reaches the cart's POKEY, clocks follow the console (`single-source`, low).
- js7800@2c1b9146 `Xm.js`: copies A7800's register comment (not independent).
- Plan: the YM2151 has its own crystal.

## How it could be settled

Read the XM schematic or CPLD equations from the maker. Measure both oscillators on a PAL console.

## Current implementation choice

The A7800 map and fixed clocks, as written in [the XM specification](../../crates/top-core/src/a7800/expansion.rs) (quirks 6 and 15).
