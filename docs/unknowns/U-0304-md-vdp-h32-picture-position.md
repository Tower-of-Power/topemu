---
system: md
component: "MD VDP horizontal timing (H32)"
question: "Is H32 X = 0 at internal H `0x01A` (die model) or `0x018` (Exodus)?"
impact: medium
impact_note: "H32 picture and borders two pixels apart against HSYNC and the HV counter"
filed_from: "VDP-H40 reconciliation on 2026-11-30"
---
# U-0304 — H32: where does the picture sit against the H counter?

- System: `md`
- Component: MD VDP horizontal timing (H32)
- Impact: **medium** — every H32 pixel, both borders and every HV-timed H32 raster effect move by two pixels against HSYNC, the H blank flag and the HV counter. Cropped pictures look the same.
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In H32 (register `$0C` bits 7 and 0 clear), which internal H count is X = 0, the first active pixel leaving the DAC? The die model says `0x01A`, the same count as H40, with a 14-pixel left border from `0x00C` and the right border running to `0x127`. Exodus's capture table says `0x018`, with a 13-pixel left border from `0x00B` and the right border ending at `0x125`.

## Why it matters

An implementation that follows one source draws the H32 picture two pixels away from where the other puts it, relative to everything the CPU and the television can time against. The H32 CRAM-dot X column in `crates/top-vdp/src/lib.rs` is die-derived. It is consistent only with the die model's start, unless the H32 write-to-DAC delay differs from H40's.

## What the references say

- **Nuked-MD sim (2026-11-30, VDP-H40)** — DAC output against `l106`, NTSC V28, line 100: H32 left border `0x00C`–`0x019`, active `0x01A`–`0x119` (cell column 0 at `0x01A`–`0x021`, column 31 at `0x112`–`0x119`), right border `0x11A`–`0x127`, front porch `0x1D2`–`0x1D8`, HSYNC `0x1D9`–`0x1F2`, back porch `0x1F3`–`0x00B`. The same run reproduces Exodus's H40 table to the pixel and Exodus's H32 HSYNC, H blank flag and counter jump. A CRAM write in the slot at `0x015` reaches the DAC at `0x017` in both modes. `hw-measured` by die analysis.
- **Exodus** (`S315-5313_Timing.cpp` header, logic-analyser captures 2012-11-02/03) — H32 left border `0x00B`–`0x017`, active `0x018`–`0x117`, right border `0x118`–`0x125`, front porch `0x126`–`0x127` then `0x1D2`–`0x1D8`, HSYNC `0x1D9`–`0x1F2`, back porch `0x1F3`–`0x00A`. `hw-measured`, one author.
- **Kabuto** — measured 13 + 14 border pixels in H40 and wrote "probably alike for H32 mode". No H32 measurement. His X = −3 CRAM-dot anchor is for H40 only.

## How it could be settled

A capture of the H32 composite or RGB output against HSYNC, with a one-pixel marker at X = 0 and at X = 255. Or a CRAM write timed by the HV counter: put a dot in the slot at internal H `0x015` and measure its distance from the first picture pixel (3 pixels if the die model is right, 1 if Exodus's start and the H40 delay both hold). Run it on an MD1 and on a late ASIC.

## Current implementation choice

`crates/top-vdp/src/lib.rs` adopts the die model (X = 0 at `0x01A` in both modes) and keeps Exodus's H32 rows beside it as a divergence. Tests that pin the H32 section edges name the die model as their oracle. No hack is registered.
