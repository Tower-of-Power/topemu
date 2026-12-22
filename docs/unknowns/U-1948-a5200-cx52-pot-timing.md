---
system: a5200
component: "5200 CX52 pot transfer curve and scan timing"
question: "How do board and controller tolerances affect endpoints and a pot conversion that sees motion or a supply change mid-scan?"
impact: medium
impact_note: "shifts stick calibration; games recalibrate"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1948 — 5200 CX52 pot transfer curve and scan timing

## Question

How do board and controller tolerances affect endpoints and a pot conversion that sees
motion or a supply change mid-scan?

## Why it matters

The sampled value controls calibration and can expose a timing error even when
steady-state values look correct.

## What the references say

The Altirra Hardware Reference Manual, 2026-01-02, §13.3 documents a minimum usable
sweep of 160 counts. Atari FD100127, June 1983 ECN #0036, §§1, 6 documents the circuit.
Altirra 4.40 uses a single charge ramp and updates its rate after integrating to the
current emulated timestamp (`src/ATAudio/source/pokey.cpp:1248-1296,3838-4012`). The fit
to real capacitance and thresholds is unknown.

## How it could be settled

Substitute calibrated resistances and switch between them at known offsets from POTGO.
Capture the capacitor voltage and compare slow and fast POT/ALLPOT observations.

## Current implementation choice

Use Altirra's nominal full-scale stick targets and an emulated-tick charge accumulator.
Preserve changes in slope through the current scan. A change between two POKEY input
clocks splits that step at its timestamp: the board gives the chip the time-weighted
mean rate for the one step, rounded down.
