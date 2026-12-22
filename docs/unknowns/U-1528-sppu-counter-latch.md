---
system: snes
component: "S-PPU1/S-PPU2"
question: "At what master clock do software and external H/V latch inputs sample relative to the PPU counter, and what does STAT78.6 report with the input low?"
impact: medium
impact_note: "light-gun and counter edge reads."
---
# U-1528 — Counter latch input phase and flag visibility

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

At what master clock do software and external H/V latch inputs sample relative to the PPU counter, and what does STAT78.6 report with the input low?

## Why it matters

Light-gun coordinates, a latch at line wrap and polling while holding the input low can disagree across references.

## What the references say

Mesen2 latches software edges at the access, schedules the Super Scope position, and returns the old flag with conditional clear (`Core/SNES/SnesPpu.cpp:1655–1683,1742–1749,1858–1878`, `InternalRegisters.cpp:329–339`). ares forces bit 6 high with the pin low (`ares/sfc/ppu/io.cpp:158–179`). [Anomie](https://github.com/gilligan/snesdev/blob/master/docs/timing.txt) reports a latch phase difference between software paths.

## How it could be settled

Observe the latch pin and bus strobes on a known board. Vary their phase against H/V wrap and repeat STAT78 reads with the pin held low and high.

## Current implementation choice

Stage 1 has no logic. The contract uses Mesen2’s flag and clear rule and treats a timestamped peripheral edge as an autonomous deadline.
