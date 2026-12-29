---
system: arcade
component: "System E RGB DAC"
question: "Does System E reproduce the SMS1 315-5124 elevated first nonzero blue tap and how does its arcade RGB output stage sum R/G/B?"
impact: low
impact_note: "exact colour fidelity vs linear 2-bit RGB"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6217 — System E RGB222 DAC levels and blue-tap curve

## Question

Do the two 315-5124 chips on Sega System E exhibit the same elevated first nonzero **blue** tap measured on retail SMS1 consoles, and what resistor-ladder/buffer transfer curve does the System E arcade RGB output stage produce?

## Why it matters

Affects exact colour matching (especially dark blues and neutral greys) between hardware captures and software RGB222-to-RGB888 conversion.

## What the references say

- **T** (`crates/top-vdp/src/sms/render.rs:28`): documents `TmEE`'s retail SMS1 divider measurements (`0, 324, 620, 916 mV`) and the elevated first nonzero blue tap on 315-5124 (`hw-measured` for the tested SMS1 console).
- No arcade-monitor RGB measurement of a System E PCB was reviewed in this study (`unknown`).

## How it could be settled

Measure RGB222 step voltages (codes 0–3 per channel) for both Front and Back VDPs on a System E PCB under standard arcade 75 Ω termination.

## Current implementation choice

No driver yet. Use uniform 2-bit expansion (`0, 85, 170, 255`) or the shared SMS1 profile as a clearly labelled provisional default until measured.
