---
system: a7800
component: "BupChip, Souper cartridge audio"
question: "Which amplitude does the BupChip firmware use for each of the 32 values of its music volume command?"
impact: low
impact_note: "The two candidates differ by 3 steps of 127 on even values."
filed_from: "[BupChip specification](../../crates/top-a7800/src/bupchip/mod.rs) (issue #1746)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3728 — BupChip music volume curve

- System: `a7800`
- Component: BupChip, Souper cartridge audio
- Impact: **low**

## Question

Which amplitude does the BupChip firmware use for each of the 32 values of its music volume command?

## Why it matters

Fades use this command. The difference between the candidates is under 0.3 dB for loud values and grows only near silence.

## What the references say

- The author calls the 5-bit operand the amplitude and gives no table (official).
- ProSystem uses four times the value, plus 3 when the value is odd, and states that this matches the author's emulator (single-source, `core/BupChip.c` lines 146-155).
- The firmware of the MiSTer core uses four times the value plus 3 for every value (single-source).

## How it could be settled

Record one steady note on a cartridge at all 32 values and compare the levels of neighbouring odd and even values.

## Current implementation choice

[The implementation](../../crates/top-a7800/src/bupchip/mod.rs) uses the ProSystem curve, because it refers to the author's own emulator.
