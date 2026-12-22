---
system: neogeo
component: "Banked fix layer"
question: "What bank does the cartridge chip hold before the first switch of a field, when does it latch the VRAM words at $7500-$75DF relative to the fix fetch of a line, how..."
impact: medium
impact_note: "cartridges with more than 128 KiB of S data (Garou, Metal Slug 3 and 4, the later King of Fighters titles and similar)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2466 — Banked fix layer

- System — `neogeo`
- Impact — medium
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

What bank does the cartridge chip hold before the first switch of a field, when does it latch the VRAM words at $7500-$75DF relative to the fix fetch of a line, how many map rows does one type 1 switch cover on hardware, and what happens to a mid-frame write of those words?

## Why it matters

A wrong initial bank or latch time shows the wrong text tiles at the top of the screen or for a line after a bank change.

## What the references say

MAME and `FBNeo` start at bank 3 and Geolith at bank 0 (neogeo_spr.cpp:194-209, neo_text.cpp:95-105, geo_lspc.c:605-655). All three read VRAM at draw time and give a switch pair two rows. The wiki says the cartridge chip latches the bits while the LSPC fetches the off-screen part of the map and that the bank persists until changed (Fix_bankswitching, oldid 9247), single-source. No reference models the latch.

## How it could be settled

A fixture with a 512 KiB S ROM that fills each bank with a distinct tile, that writes the bank words on different lines and cycles within a line, and that records the tile drawn on each row of the first and later fields on a cartridge board. The CMC die or a logic capture of the P bus would settle the latch.

## Current implementation choice

Compute the banks from VRAM at the line output event, with initial bank 3 (MAME and `FBNeo`).

Implemented in `top_neogeo::fetch` (I-NG-LSPC2, #877): the chip asks the adapter once per cell per line, and the adapter reads VRAM at that moment.
