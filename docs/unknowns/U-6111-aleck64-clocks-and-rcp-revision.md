---
system: arcade
component: "Aleck 64 clocks and silicon revisions"
question: "Do E90 and E92 motherboards use the exact retail NTSC N64 crystals, PLL ratios, and VR4300/RCP silicon revisions?"
impact: medium
impact_note: "affects master tick grid, VI/AI rates, and PRId/MI_VERSION readback"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6111 — Aleck 64 clocks and VR4300/RCP revisions

## Question

Do Seta E90 and E92 motherboards fit the exact same crystal frequencies as
retail NTSC `NUS-001` (yielding 93.75 MHz VR4300, 62.5 MHz RCP, and
`535_500_000 / 11` Hz VI/AI clock), and what `PRId` and `MI_VERSION` silicon
revisions do their `CPU-NUS` and `RCP-NUS` parts report?

## Why it matters

Even small crystal deviations shift audio sample rates and field timing over
long runs. Software can inspect CP0 `PRId` and `MI_VERSION` during startup.

## What the references say

- **MAME and community hardware summaries** (`consensus`) report 93.75 MHz
  VR4300 and 62.5 MHz RCP, matching retail `NUS-001`.
- Crystal markings and exact `PRId` / `MI_VERSION` values read from E90 and E92
  boards were not verified during this research session.
- Retail N64 oscillator uncertainty remains in `U-5103` / `ADR-0059 §2`.

## How it could be settled

Read crystal frequency markings from E90 and E92 PCB photographs and log CP0
`PRId` and `MI_VERSION` on real hardware. Measure audio rate against video
fields over an extended capture.

## Current implementation choice

No driver yet. Plan proposes reusing the retail NTSC N64 tick grid
(`ClockRatio::new(267_750_000_000, 1)`) on `DomainId::Arcade = 28`.
