---
system: arcade
component: "TourVisión joypad injection and multitap mux"
question: "How does the hardware multiplex P1/P2 lockouts, Port A injection, and multitap ports 0-7?"
impact: medium
impact_note: "control responsiveness, BIOS macro accuracy, and 2P games"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6257 — Joypad injection and multitap mux

## Question

How does the real TourVisión V4 joypad multiplexer decode `HuC6280` `SEL`/`CLR` for ports `0–7`, how does `D8155HC` Port A bit 3 behave, and what is the exact active polarity and timing of BIOS-injected button presses on joypads 1 and 2?

## Why it matters

Automated startup macros and Start-button sequences depend on accurate injection polarity, pulse width, and lockout gating without dropping real player presses.

## What the references say

MAME `src/mame/pce/tourvis.cpp:215–221, 583–612` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) models Port A bit 4 active-high (P1) and bit 5 active-low (P2), ignores Port A bit 3 (`set when pressing a button on joypad 2`), and returns `0xFF` for multitap ports `2–7` (`single-source (MAME)`). System11 (`?p=1943`) measured macro pulse widths of ~1/10 second via *Aero Blasters* timing (`hw-measured` for effective hold duration).

## How it could be settled

Inspect the analog/digital mux ICs (`SN74LS257`, `74LS157`, `SN74LS08`) between `D8155HC` Port A/B and the PC Engine joypad lines on a V4 PCB.

## Current implementation choice

No driver yet. Plan follows MAME's Port A/B lockout and asymmetric injection polarity model provisionally.
