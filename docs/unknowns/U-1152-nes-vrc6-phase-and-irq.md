---
system: nes
component: "VRC6"
question: "Which step follows pulse enable, does a shift write affect a running divider immediately, and how do prescaler edges behave on non-NTSC consoles?"
impact: medium
impact_note: "Phase controls synchronized starts and transitions. The IRQ prescaler affects raster timing even when CPU clocks and PPU dots use different ratios."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1152 — VRC6 first pulse phase, halt transitions and regional IRQ

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which step follows pulse enable, does a shift write affect a running divider immediately, and how do prescaler edges behave on non-NTSC consoles?

## Why it matters

Phase controls synchronized starts and transitions. The IRQ prescaler affects raster timing even when CPU clocks and PPU dots use different ratios.

## What the references say

[NESdev VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio) describes the duty sequencer and the period shift. Mesen2 preserves the current divider and advances phase upward (`Core/NES/Mappers/Audio/Vrc6Pulse.h:24-71`). Its IRQ subtracts three prescaler units per M2 (`Core/NES/Mappers/Konami/VrcIrq.h:45-94`).

## How it could be settled

Trace DAC pins and IRQ against M2 while toggling enable, halt and frequency shift, including writes one M2 either side of expiry on each timing profile.

## Current implementation choice

Use the reference divider, phase and CPU-relative IRQ, with the held DAC driven during halt.
