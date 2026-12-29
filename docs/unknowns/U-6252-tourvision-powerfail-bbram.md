---
system: arcade
component: "TourVisión power-fail TRAP and D4465C RAM"
question: "How is TRAP triggered on power loss and how much of the D4465C SRAM is decoded?"
impact: medium
impact_note: "battery-backed credit retention and NVRAM size"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6252 — Power-fail TRAP and D4465C battery RAM

## Question

What circuit asserts `D8085AHC` `TRAP` during power-off, and how much of the 8 KiB `NEC D4465C` CMOS static RAM is decoded in the `0xE000` window?

## Why it matters

The V4 BIOS validates a checksum saved by the `TRAP` handler to decide whether to retain purchased play time and slot scores across power cycles. The physical `D4465C` is 8 KiB, while MAME maps only 512 bytes (`E000–E1FF`).

## What the references say

MAME `src/mame/pce/tourvis.cpp:44–45, 79, 240, 706` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) maps `E000–E1FF` (512 B) as RAM and notes `TRAP` power-fail handling is unimplemented (`single-source (MAME)`). The PCB diagram includes an `LM393N` comparator and `BT1` (`3.6 V` NiCd). System11 (`?p=1785`) confirms battery-backed credit retention on V4 (`hw-measured`).

## How it could be settled

Trace the `D4465C` upper address lines (`A9–A12`) and the `LM393N` comparator output feeding `D8085AHC` `TRAP`.

## Current implementation choice

No driver yet. Plan exposes a `512 B` battery region initially and models an explicit `TRAP` power-fail hook.
