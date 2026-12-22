---
system: nes
component: "MMC5 audio"
question: "Which pulse and envelope divider phases apply by timing profile, and how do DMA, open bus and immediate enable writes interact with PCM trip?"
impact: high
impact_note: "Pulse timing sets pitch and transient phase. PCM read ordering determines the actual DAC byte and IRQ delivered to the CPU."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1158 — MMC5 pulse divider and PCM bus edges

- System — `nes`
- Impact — high
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which pulse and envelope divider phases apply by timing profile, and how do DMA, open bus and immediate enable writes interact with PCM trip?

## Why it matters

Pulse timing sets pitch and transient phase. PCM read ordering determines the actual DAC byte and IRQ delivered to the CPU.

## What the references say

[NESdev MMC5 audio](https://www.nesdev.org/wiki/MMC5_audio) describes the zero sentinel, IRQ and measured random startup DAC. Mesen2 omits PCM read mode and IRQ (`Core/NES/Mappers/Audio/Mmc5Audio.h:67-149`). ares uses the doubled pulse interval and partial PCM read handling (`ares/fc/cartridge/board/hvc-exrom.cpp:64-88` and `ares/fc/cartridge/board/hvc-exrom.cpp:242-266`).

## How it could be settled

Probe pulse pins and PCM DAC across timer writes, controlled bus reads and simultaneous IRQ sources on MMC5 and MMC5A.

## Current implementation choice

Use the APU-style pulse period as the provisional divider, an independent envelope/length clock, and the published zero-trip model. Initialize the DAC deterministically.
