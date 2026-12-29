---
system: arcade
component: "System C/C2 NVRAM and 315-5296 I/O quirks"
question: "Which Work RAM bytes are battery-backed on System C/C2, and how do 315-5296 CNT dividers, DDR overrides, and unmapped reads behave?"
impact: medium
impact_note: "Borench cold boot, Thunder Force AC prototype I/O, and bus reads"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6083 — System C/C2 battery Work RAM, 315-5296 CNT dividers, and unmapped reads

## Question

On System C and System C2 PCBs, is the full 64 KiB Work RAM (`$E00000–$E0FFFF`) battery-backed (and what power-on fill occurs when fresh/uninitialized), how do the `315-5296` `CNT` register clock dividers (`CNT2`, `CKOT`) and port direction behavior operate on silicon, and what do unmapped 68000 addresses and unused `315-5296` offsets (`$10–$3F`) return when read?

## Why it matters

MAME notes that *Borench* (`borencha`) produces no sound unless NVRAM defaults to `$FF`, *Puyo Puyo* had memory-test hangs in earlier revisions, and the Japanese prototype of *Thunder Force AC* (`tfrceacjpb`) writes `$58` to the `315-5296` DDR register while still expecting input reads on ports A–D.

## What the references say

MAME `segac2.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 60, 1951, 2006–2010, `single-source`) lists battery-backed RAM as a `TODO`, defaults the entire 64 KiB `$E00000–$E0FFFF` RAM to `$FF`, and applies a `0x0F` DDR override for `tfrceacjpb`. MAME `315_5296.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 17–23, 134–147, `single-source`) marks `CNT` clock dividers as `TODO` and notes that unused offsets return 68000 prefetch residue on System 16 derivatives rather than `$FF`.

## How it could be settled

Inspect power-rail wiring to the Work RAM SRAM ICs on `171-5880B` and `171-5992A` PCBs, test `315-5296` `CNT` outputs and `DDR` readback on hardware, and read unmapped 68000 windows with a diagnostic ROM.

## Current implementation choice

No driver yet. Declare 64 KiB `BatterySram` with erased byte `$FF` for System C/C2 and implement `315-5296` ports A–H, `"SEGA"` ID, `DDR`, and `CNT0–2` outputs cleanly while logging unmodeled `CNT` divider writes.
