---
system: neogeo
component: "C ROM addressing"
question: "What does the cartridge sprite address decode return for a tile number at or above the populated C ROM tile count, on a cartridge whose C image is not a power of two,..."
impact: low
impact_note: "a few cartridges whose C ROM pair image is not a power of two in size; others are unaffected"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2465 — C ROM addressing

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

What does the cartridge sprite address decode return for a tile number at or above the populated C ROM tile count, on a cartridge whose C image is not a power of two, and do unpopulated C ROM address lines mirror, float or read as zero?

## Why it matters

A game that selects a tile number past its data (a stale or uninitialised sprite entry, or a glitch screen) shows transparent pixels, a mirror of the start or random pens.

## What the references say

MAME zero-fills its decoded array up to the next power of two, so those tiles are transparent (neogeo_spr.cpp:542-562,662-696). `FBNeo` marks them transparent (neo_run.cpp:665-667, neo_sprite.cpp:307-330). Geolith wraps the byte offset modulo the image size (geo_lspc.c:925-928). All three agree for power-of-two images. Static analysis only; no hardware capture.

## How it could be settled

A fixture that fills the C image with distinct tiles, sets tile numbers between the image size and the next power of two on a real cartridge board, and records the pens. A schematic of the C ROM chip-select and address wiring would settle which lines are connected.

## Current implementation choice

Mask the tile number to the next power of two of the tile count; masked numbers at or above the populated count read transparent (MAME and `FBNeo`).
