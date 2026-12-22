---
system: nes
component: "Namco 163 board"
question: "Which boards require the exact high-nibble WRAM key, and how are the auxiliary pins and diagnostic CHR substitution wired?"
impact: medium
impact_note: "A permissive key can corrupt saves. Diagnostic or pin-driven modes can change CHR and IRQ behavior on boards using them."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1155 — N163 protection mask and special pin decode

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

Which boards require the exact high-nibble WRAM key, and how are the auxiliary pins and diagnostic CHR substitution wired?

## Why it matters

A permissive key can corrupt saves. Diagnostic or pin-driven modes can change CHR and IRQ behavior on boards using them.

## What the references say

[NESdev mapper 19](https://www.nesdev.org/wiki/INES_Mapper_019) specifies the high nibble and reports the diagnostic mode. ares checks the full key (`ares/fc/cartridge/board/namco-163.cpp:136-155`). The Mesen2 N163 path checks bit 6 (`Core/NES/Mappers/Namco/Namco163.h:36-49`).

## How it could be settled

Measure write gating for every upper nibble and capture the CHR outputs with the diagnostic bank selected across known chip markings and wiring.

## Current implementation choice

Use the full high-nibble key and normal banking. Model auxiliary outputs only where board evidence identifies a connected function.
