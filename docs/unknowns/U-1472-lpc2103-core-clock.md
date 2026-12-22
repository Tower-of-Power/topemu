---
system: a2600
component: "LPC2103 clock"
question: "Is the ARM clock exactly 70 MHz on Harmony and Melody (crystal and PLL setting), and what do Harmony Encore and LPC213x-class boards use?"
impact: medium
impact_note: "the clock sets the ratio of ARM clocks to 6507 cycles."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1472 — Core clock of Harmony, Melody and the larger parts

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

Is the ARM clock exactly 70 MHz on Harmony and Melody (crystal and PLL setting), and what do Harmony Encore and LPC213x-class boards use?

## Why it matters

Both references fix 70 MHz; Stella also detects a 60 MHz machine-code pattern and keeps a 60 MHz LPC213x row for later. The ratio drives every stall.

## What the references say

Stella d3b63f6 `Thumbulator.hxx:205-212`, `Thumbulator.cxx:2924-2948`; Gopher2600 ad4c8d5 `hardware/preferences/arm_preferences.go:140`; MAME c94e98d `harmony_melody.cpp:84` (70 MHz). Consensus on 70 MHz; no source states the PLL programming.

## How it could be settled

Read the PLL registers (PLLCON, PLLCFG) from a driver image or a running board; time an empty loop against the TIA.

## Current implementation choice

70,000,000 Hz, fixed.
