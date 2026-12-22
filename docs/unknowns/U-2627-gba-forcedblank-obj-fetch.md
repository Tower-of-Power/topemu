---
system: gba
component: "Which OBJ/OAM slots persist during forced blank, and what is the exact assertion and release phase"
question: "Which OBJ/OAM slots persist during forced blank, and what is the exact assertion and release phase?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2627 — Which OBJ/OAM slots persist during forced blank, and what is the exact assertion and release phase

- System: `gba`
- Component: PPU

## Question

Which OBJ/OAM slots persist during forced blank, and what is the exact assertion and release phase?

## Why it matters

Raster effects and memory access when a game uses blanking for uploads.

## What the references say

GBATEK gbatek.htm:821-829 describes video memory access in forced blank. NanoBoyAdvance hw/ppu/ppu.hh:402-439 suppresses BG reads and still runs OBJ fetches with live OBJ enabled. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep DISPCNT bit 7 writes around OAM and pattern slots and log grant waits and LCD output on real hardware.

## Current implementation choice

Use the live-or-latched blank gate for BG/merge and the live OBJ fetch enable.
