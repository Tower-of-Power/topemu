---
system: arcade
component: "TourVisión shift-register displays (JP105/JP106)"
question: "What are the exact pinouts and shift-register ICs behind JP105 and JP106 across display variants?"
impact: low
impact_note: "external timer, bonus-time score, and selection lamp readouts"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6258 — Shift-register display boards (JP105/JP106)

## Question

What are the exact pinouts, shift-register IC types, and latching edge polarity of the external marquee (`JP105`, 16-pin) and control-panel (`JP106`, 14-pin) display boards across the three known enclosures?

## Why it matters

TourVisión cabinets show remaining play time, per-slot bonus-time scores, and active-slot lamps exclusively on these external LED boards.

## What the references say

MAME `src/mame/pce/tourvis.cpp:229–238, 654–695` (`7713cf7196a5f412c206117ce2c0d01320e5379f`) shifts `time_shift` LSB-first and `score_shift` MSB-first on the rising edge of `PC1`, latches on the rising edge of `PC4`, and decodes BCD with `74LS247` (`15` = blank) (`single-source (MAME)`). System11 (`?p=1785`, `?p=2960`) photographed the dedicated 4-score marquee, the 5-display add-on (Spanish/French), and the compact display unit, noting `JP106` carries 5 V, GND, and three serial lines (`hw-measured` for existence and bonus-time behaviour).

## How it could be settled

Schematic-trace one `JP105` marquee/add-on PCB and one `JP106` control-panel display module.

## Current implementation choice

No driver yet. Plan decodes shift registers on rising `PC1`/`PC4` and exposes the snapshot through family debugger extensions.
