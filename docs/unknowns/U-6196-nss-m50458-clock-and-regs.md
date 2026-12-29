---
system: arcade
component: "NSS M50458 OSD clock and registers"
question: "What dot clock, serial line mapping and register semantics (120h, 124h, 127h, scroll/start offsets) govern the NSS M50458-001SP?"
impact: medium
impact_note: "Menu layout, positioning, scrolling and enable/blanking depend on these registers and clock."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6196 — NSS M50458 OSD clock and registers

## Question

What effective dot clock does `M50458-001SP` derive from its `14.31818 MHz`
crystal (and `OSCIN` divider bit `125h.7`), which exact bits of Z80
`port $02/$82.W` drive OSD clock/data/CS, and how do registers `120h`, `124h`,
`127h` and the horizontal/vertical start and scroll fields behave?

## Why it matters

MAME currently clocks `M50458` at an arbitrary `4 MHz`, guesses vertical
scroll wrap behavior, ignores `120h`/`124h` and most of `127h`, and renders
the OSD on a separate 288×216 screen.

## What the references say

- `single-source` (MAME `nss.cpp:41,72,772`, `m50458.cpp:10–17,51–116,256–295`):
  PCB survey records `14.31818 MHz` on pins 28–29 while machine config passes
  `4000000` (`TODO: correct clock`); `vreg_120_w` and `vreg_124_w` are empty;
  `vreg_127_w` implements only bit 5 (`RAMERS`); serial `set_clock_line` uses
  bit 7, `write_bit` bit 5, `set_cs_line` bit 4.
- `single-source` (`fullsnes.htm:23189–23201,23809–23932`): documents all 8
  register bitfields (including `120h` P0–P5/YM/BLNK/RGB/CSYN, `125h.7`
  `4×fsc` vs `2×fsc`, `127h` sync/RGB/composite enables), notes `port 02h/72h/EAh`
  OSD accesses toggle bits 7 and 6 together, and estimates 12 OSD pixels ≈ 8
  SNES pixels.

## How it could be settled

Locate the Mitsubishi `M50458` datasheet or probe pins 28–29, serial lines
from `IC45`, and RGB/CSYN outputs on an `NSS-01-CPU` board while running the
NSS BIOS menu and instruction-scroll screens.

## Current implementation choice

No NSS driver yet. Implement serial word framing (LSB-first 16-bit address
then auto-incrementing words) and record `120h`/`124h`/`127h` plus scroll
geometry as provisional pending capture.
