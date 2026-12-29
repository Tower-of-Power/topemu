---
system: arcade
component: "TourVisión D8155HC timer clock"
question: "What divider derives the NEC D8155HC timer input clock from XT1?"
impact: high
impact_note: "play-time countdown accuracy and macro timing"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6251 — D8155HC timer input clock divider

## Question

What physical prescaler drives the `NEC D8155HC` `TIMER IN` pin from `XT1` (`6.144 MHz`) on TourVisión V1 and V4 PCBs?

## Why it matters

Every coin-time second, bonus-time ("score") increment, timeout grace period, display multiplex cycle, and V4 startup macro step is timed from `D8155HC` `TIMER OUT` (`RST 5.5`).

## What the references say

MAME `src/mame/pce/tourvis.cpp:42–43, 571–572` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) uses `6.144 MHz / 32 = 192 kHz`, explicitly noting this is derived from observing 100 BIOS ticks per second rather than measured on hardware (`single-source (MAME)`). The V4 PCB diagram lists `MC14017BCP` and `GD74LS393` counter/divider ICs.

## How it could be settled

Trace the `D8155HC` `TIMER IN` pin back to `XT1` or `D8085AHC` `CLK OUT` on a V4 PCB and measure its frequency with a logic analyzer or scope.

## Current implementation choice

No driver yet. Plan adopts `XT1 ÷ 32` (`192 kHz`) provisionally.
