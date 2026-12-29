---
system: arcade
component: "TourVisión XT2 master oscillator"
question: "Is the PC Engine master crystal XT2 actually 21.32825 MHz or 21.477272 MHz?"
impact: high
impact_note: "frame rate, PSG pitch, and timebase choice"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6250 — XT2 master oscillator frequency

## Question

Does a real TourVisión motherboard clock its PC Engine chipset from a `21.32825 MHz` crystal (`XT2`, marked `UNI 90-H`) or from the retail NTSC `21.477272 MHz` oscillator?

## Why it matters

`21.32825 MHz` is 0.694% slower than retail NTSC `21.477272 MHz`, shifting 262-line refresh from 60.05 Hz to 59.64 Hz, 263-line refresh from 59.83 Hz to 59.41 Hz, and every PSG pitch slightly flat. It also determines the board's exact `ClockRatio` on `DomainId::Arcade` and whether `top-audio::pce::PceMixer` must be parameterized away from `PceTimebase`.

## What the references say

MAME's V4 integrated PCB ASCII diagram in `src/mame/pce/tourvis.cpp:97` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) lists `XT2 = 21.32825 MHz UNI 90-H` (`single-source (MAME)`), while `src/mame/pce/pcecommn.h:26` clocks the driver with `21,477,272 Hz` (`consensus` for retail PC Engine consoles). System11's teardowns (`?p=1785`) note that V1 and standard V4 reuse a stripped retail PC Engine PCB.

## How it could be settled

Read crystal markings and measure `XT2` with a frequency counter or oscilloscope across V1, standard V4 sub-boards, and V4 integrated motherboards.

## Current implementation choice

No driver yet. Planned provisional grid uses retail NTSC `XT2` (`1_693_440_000_000 / 1` Hz, matching `64 × PceTimebase`) until measured.
