---
system: a5200, a7800
component: "SALLY `/HALT` sample point"
question: "At which edge and with what setup time does the SALLY die sample `/HALT`?"
impact: low
impact_note: "ownership is by whole CPU cycle"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1900 — SALLY `/HALT` sample point

- System — `a5200`, `a7800`
- Impact — low
- Source keys and contract — `crates/top-6502` header, 6502C SALLY variant
  points 1 and 2, references 31, 33 to 35; #447

## Question

At which edge does the SALLY die sample `/HALT`, with what setup time, and
does any part of the response differ from the discrete 400/800 circuit?

## Why it matters

It decides whether a pin change near a cycle boundary costs that cycle or the
next, and therefore the latest cycle in which a DMA master can stop a write.

## What the references say

The 400/800 schematic latches `/HALT` with a flip-flop clocked by phase 1,
which gates the CPU clock, the address buffers and R/W for one whole cycle.
SALLY integrates that function. No data sheet or die analysis of the chip's
own latch was found. Altirra and Atari800 take whole cycles.

## How it could be settled

Capture `/HALT`, φ0, φ2, R/W and the address bus on a 5200 or 7800 while
display DMA interrupts a store loop. A SALLY die trace would also settle it.

## Current implementation choice

`/HALT` owns whole CPU cycles, decided at the boundary where phase 2 falls and
phase 1 rises. A master states which cycles start with the pin low.
