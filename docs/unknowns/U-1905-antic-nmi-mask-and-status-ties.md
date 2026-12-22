---
system: a5200
component: "ANTIC NMI mask and status ties"
question: "Resolve pulse width, late mask cutoff and the NMIST write tie."
impact: medium
impact_note: "raster interrupt handlers."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1905 — ANTIC NMI mask and status ties

## Question

What are the 5200 pulse width, the last NMIEN disable cycle, and the result of NMIRES
during the status set window?

## Why it matters

Raster code can enable or suppress an interrupt at the boundary, and CPU IRQ entry
can overlap the short pulse.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 74–76 and 97, describes late enable, permits disabling through cycle 8 and
documents a missed-NMI window. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:594–665, 1857–1867` , uses the c7 enable sample for a
c8 pulse, detects a newly enabled source at c8 for a c9 pulse, and keeps newly set
status when NMIRES is written at c7 (single-source, conflicting disable rule).

## How it could be settled

Sweep NMIEN and NMIRES from c5–9 on a blank DLI or VBI line, capture NMI and PHI2,
and repeat while shifting a CPU IRQ entry across the pulse.

## Current implementation choice

Use the two-sample Altirra rule, preserve the pending edge independently of NMIST,
and let SALLY own the interrupt microsequence.
