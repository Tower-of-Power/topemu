---
system: arcade
component: "TourVisión RGBS amplifier"
question: "What are the output voltage levels, impedance, and sync polarity of the RGBS amplifier?"
impact: low
impact_note: "analog CRT presentation accuracy (no effect on digital RGB)"
filed_from: "[TourVisión hardware research](../research/tourvision/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6262 — RGBS transistor amplifier

## Question

What are the exact resistor/transistor values, output amplitude, DC offset, termination impedance, and composite sync polarity/width of the four-bank RGBS amplifier between the `HuC6260` and the JAMMA edge connector?

## Why it matters

Affects analog video fidelity and CRT monitor compatibility; digital framebuffer output from `HuC6260` 9-bit GRB333 is unaffected.

## What the references say

System11 (`?p=1785`) documented four banks of transistors and resistors raising PC Engine RGB to arcade spec, noting that an early V1 dev board had RGBS adjustment pots later replaced by 0-ohm links on production PCBs (`hw-measured` for circuit presence). MAME `src/mame/pce/tourvis.cpp` does not model analog video output levels.

## How it could be settled

Trace the four amplifier banks on V1 and V4 PCBs and capture RGBS waveforms under a 75-ohm / arcade CRT load.

## Current implementation choice

No driver yet. Digital RGB palette output from `top-huc6270::vce::Vce` is used directly.
