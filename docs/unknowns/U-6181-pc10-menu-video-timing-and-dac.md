---
system: arcade
component: "PlayChoice-10 Z80 menu video generator"
question: "What are the exact scanline/dot totals, VRAM wait states, DISPMASK blanking behaviour, and 82S129 colour PROM DAC levels of the PlayChoice-10 menu video circuit?"
impact: medium
impact_note: "menu screen geometry, timing, and colour fidelity on PlayChoice-10"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6181 — PlayChoice-10 menu video raster timing, DISPMASK, and 82S129 DAC

## Question

For the discrete TTL video circuit driving the PlayChoice-10 Z80 instruction
and menu monitor (`$9000–$97FF` VRAM, `8 KiB` character ROM, and 3× `82S129`
colour PROMs):
1. What are the exact pixel clock, horizontal/vertical blanking intervals, and
   active display dimensions (`256 × 224` vs `256 × 240`)?
2. Does Z80 access to `$9000–$97FF` during active scan insert wait states or
   cause visual snow, or is VRAM dual-ported / interleaved with the pixel
   counter?
3. What are the exact resistor-ladder weights on the 4-bit outputs of the
   three `82S129` colour PROMs, and does `DISPMASK` blank only the RGB lines
   while preserving composite sync?

## Why it matters

Menu raster geometry defines the canonical `AuxScreenDesc` (`AUX1`) dimensions
for dual-monitor PlayChoice-10 and the single-monitor switch surface. Exact
VRAM arbitration determines whether Z80 menu updates require wait-state
modelling.

## What the references say

MAME (`M2`) renders the PlayChoice-10 Z80 menu as a `32 × 30` / `256 × 224`
tilemap with immediate Z80 VRAM access and standard resistor-weighted `82S129`
4-bit RGB colour lookup (`single-source`). Nintendo schematics (`S2`) document
the TTL counter chain and colour PROM resistors, which have not yet been
audited line-by-line into a cycle-exact spec.

## How it could be settled

Audit the `PC10-CPU` video generator and colour PROM output stage in the
official schematics (`S2`) and capture HSync/VSync and Z80 `/WAIT` on a
PlayChoice-10 PCB during VRAM fills.

## Current implementation choice

No driver yet. Plan targets `256 × 224` `Rgb888` canonical auxiliary output
(`ADR-0078`) with resistor-weighted `82S129` palette lookup and zero Z80 VRAM
wait states until the TTL divider chain in `S2` is transcribed.
