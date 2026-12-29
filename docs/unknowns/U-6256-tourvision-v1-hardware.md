---
system: arcade
component: "TourVisión V1 board and BIOS"
question: "What drive 0xB000 bits 4-7 on V1 and why is tourvisv1 non-working in MAME?"
impact: medium
impact_note: "V1 revision emulation and attract/start flow"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6256 — V1 inputs and hardware behaviour

## Question

What signals drive `0xB000` bits 4–7 on TourVisión V1, is V1 strictly single-player, and what prevents `VT-1.1`/`VT-2.0` from running properly under MAME's model?

## Why it matters

V1 is an earlier shipped revision with distinct 8155 port wiring and no Game ID table. It must be understood independently rather than assuming V4 behaviour.

## What the references say

MAME `src/mame/pce/tourvis.cpp:38–41, 263–290, 1025` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) marks `tourvisv1` `MACHINE_NOT_WORKING` and notes that lockout/Run were deduced from BIOS disassembly and System11's description, with `0xB000` bits 4–7 unknown (`single-source (MAME)`). System11 (`?p=1785`) describes V1 gameplay, Run-based pause grace period, and P1+P2 Start return-to-select.

## How it could be settled

Trace `0xB000` and the joypad buffer ICs on a real V1 PCB and capture a working boot-to-game run against `VT-2.0`.

## Current implementation choice

No driver yet. Plan targets V4 (`tourvision`) first and schedules V1 (`tourvision_v1`) for milestone M5.
