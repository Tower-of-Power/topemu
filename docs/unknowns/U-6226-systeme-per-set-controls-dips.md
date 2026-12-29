---
system: arcade
component: "System E per-set configs"
question: "What are the exact screen orientations, control kits, and DIP switch bank definitions for each of the nine System E titles?"
impact: medium
impact_note: "per-game rotation, playable controls, and operator settings"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6226 — Per-set control kits, orientations, and DIP banks

## Question

For each target System E title (`fantzn2`, `opaopa`, `tetrisse`, `astrofl`, `ridleofp`, `hangonjr`, `transfrm`, `slapshtr`, `megumi`), what are:
1. Cabinet screen orientation (`Rot0`, `Rot90`, or `Rot270`) and aspect ratio (4:3 vs 3:4)?
2. Exact control kit (*Slap Shooter* digital vs analogue/trackball; button counts per game)?
3. Both 8-bit DIP switch bank definitions (masks, defaults, coinage, lives, difficulty, cabinet, test)?
4. Whether any game or revision carries battery-backed SRAM/EEPROM (believed none on stock System E)?

## Why it matters

`ScreenSpec`, `DipBank`, `NvramDecl`, and `ArcadeSession` port devices are declared statically per `GameDef` under ADR-0075.

## What the references say

- **N** (Nicole Express): reports *Megumi Rescue* as a vertical-screen location-test/unreleased System E title (`single-source`).
- **M** (secondary listings): lists *Slap Shooter*, *Hang-On Jr.*, *Transformer*, *Astro Flash*, *Opa Opa*, *Fantasy Zone II*, *Tetris*, *Riddle of Pythagoras*, and *Megumi Rescue*, without pinned per-game `PORT_DIPNAME` / `ROT` tags inspected in this study (`unknown`).

## How it could be settled

Inspect pinned `mamedev/mame` `src/mame/sega/segae.cpp` game declarations and operator manuals for each title.

## Current implementation choice

No driver yet. Populate exact `ScreenSpec`, `DipBank`, and control kit metadata in Stage 0 / M3 / M5.
