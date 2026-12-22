---
system: nes
component: "AY-3-8910 / YM2149F / 5B"
question: "How do AY and YM DAC steps depend on load, and which startup phase, noise seed and zero-period cases differ across AY-3-8910, YM2149F and 5B?"
impact: medium
impact_note: "Low envelope codes and zero-period behavior affect transients, and saved divider phase affects repeatable output."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1150 — AY-family loaded DAC curves and reset phase

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

How do AY and YM DAC steps depend on load, and which startup phase, noise seed and zero-period cases differ across AY-3-8910, YM2149F and 5B?

## Why it matters

Low envelope codes and zero-period behavior affect transients, and saved divider phase affects repeatable output.

## What the references say

The [YM2149 data sheet](https://dtech.lv/files_ym/ym2149.pdf) gives reset and divider behavior. [NESdev 5B measurements](https://www.nesdev.org/wiki/Sunsoft_5B_audio) describe silent low levels and zero as period one for 5B. Mesen2 models fixed volume and tone only (`Core/NES/Mappers/Audio/Sunsoft5bAudio.h:19-74` and `Core/NES/Mappers/Audio/Sunsoft5bAudio.h:99-116`).

## How it could be settled

Record loaded DC steps and toggle intervals on each named chip, including the first cycle after reset and period changes to and from zero.

## Current implementation choice

Use nominal integer DAC tables, deterministic zeroed phases and noise seed 1. Use the documented 5B zero-period rule and provisional standalone envelope half-interval.
