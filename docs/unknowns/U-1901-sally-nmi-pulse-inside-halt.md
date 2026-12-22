---
system: a5200, a7800
component: "NMI pulse inside halted cycles"
question: "Is an NMI pulse that starts and ends while SALLY has no clock still taken?"
impact: low
impact_note: the edge is latched
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1901 — NMI pulse wholly inside halted SALLY cycles

- System — `a5200`, `a7800`
- Impact — low
- Source keys and contract — `crates/top-6502` header, 6502C SALLY variant
  point 4, references 31, 33 and 34; #447

## Question

If NMI falls and rises again while `/HALT` keeps the CPU without a clock, is
the edge still taken?

## Why it matters

A lost edge would drop a display list or vertical blank interrupt that arrives
during a long DMA run.

## What the references say

Altirra latches the interrupt when it is asserted and takes it after release.
The NMOS edge detector samples in phase 2, which the 400/800 circuit does not
supply to a halted CPU. ANTIC's NMI pulse width against its DMA runs was not
measured.

## How it could be settled

On hardware, drive a pulse of known width into NMI during a DMA run, or
capture ANTIC's NMI and `/HALT` outputs together and count handler entries.

## Current implementation choice

The edge is latched and counts as first sampled in the first cycle that runs.
