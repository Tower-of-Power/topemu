---
system: nes
component: "Sunsoft 5B / FME-7"
question: "Which untagged mapper-69 boards populate a functional PSG, and which PSG latches reset when M2 stops?"
impact: medium
impact_note: "A silent board must suppress audio strobes while preserving FME-7 behavior. A reset-dependent phase affects the first audible samples."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1151 — Sunsoft 5B board identification and reset

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which untagged mapper-69 boards populate a functional PSG, and which PSG latches reset when M2 stops?

## Why it matters

A silent board must suppress audio strobes while preserving FME-7 behavior. A reset-dependent phase affects the first audible samples.

## What the references say

[NESdev FME-7](https://www.nesdev.org/wiki/Sunsoft_FME-7) distinguishes the chips, and [5B audio](https://www.nesdev.org/wiki/Sunsoft_5B_audio) documents the PSG decode. Mesen2 instantiates 5B audio unconditionally (`Core/NES/Mappers/Sunsoft/SunsoftFme7.h:26-38`). The resolver accepts board metadata corrections (`docs/adr/0029-nes-family.md:311-317`).

## How it could be settled

Verify PCB population under known payload hashes and measure PSG register retention across console resets on an audible cartridge.

## Current implementation choice

Use silent 69.0/69.2 and audible 69.1 or verified board evidence. Preserve PSG state across soft reset unless a discovered board-local reset applies.
