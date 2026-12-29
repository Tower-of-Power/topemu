---
system: arcade
component: "Mega-Tech secondary VDP and BIOS Z80 clocks"
question: "Which SMS VDP silicon (315-5124 or 315-5246) populates Mega-Tech, and what exact clocks drive it and the BIOS Z80?"
impact: high
impact_note: "menu monitor timing, 224-line support, and countdown timer accuracy"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6095 — Mega-Tech secondary SMS VDP revision, sync phase, and BIOS Z80 clock

## Question

Does the Sega Mega-Tech board populate a `315-5124` (SMS1) or `315-5246` (SMS2) VDP for the secondary 9-inch menu/timer monitor, what oscillator/divider drives both that VDP and the BIOS Z80 (`mtbios`), and are the main `315-5313` and secondary SMS VDP locked to the same crystal?

## Why it matters

`315-5124` lacks the 224-line extended Mode 4 height and has SMS1 R2–R6 address-mask gates, whereas `315-5246` supports 224-line mode (`top-vdp/src/sms/mod.rs`). Any clock error on `mtbios` or its VDP directly skews the real-time coin countdown timer displayed on the top monitor.

## What the references say

MAME `megatech.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 146, 667, 700, `single-source`) declares the member pointer as `sega315_5124_device` (base class) but instantiates `SEGA315_5246` at `MASTER_CLOCK / 5` with a `/* ?? */` comment, and clocks `mtbios` at `MASTER_CLOCK / 15` with a `/* ?? */` comment, using `53,693,100 Hz` rather than standard NTSC `53,693,175 Hz`.

## How it could be settled

Inspect IC silkscreen markings and crystal oscillators on an authentic Mega-Tech motherboard (and PAL/export revisions if any), and measure the Z80 `CLK` and secondary VDP `MCLK` pins relative to the `315-5313` master clock.

## Current implementation choice

No driver yet. Provisionally schedule `mtbios` at `XL2 / 15` and the secondary VDP at `XL2 / 5` on the `3 × 53,693,175 Hz` grid, supporting selectable `Revision::Sms1` / `Revision::Sms2` in `top-vdp::sms` until verified on hardware.
