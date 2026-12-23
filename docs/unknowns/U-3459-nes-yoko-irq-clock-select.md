---
system: nes
component: "Mapper `83` (Cony / Yoko ASIC)"
question: "Which data bits of register `$8318` make PPU A12 the clock of the IRQ counter?"
impact: low
impact_note: "matters only to software that writes a value other than `$00` or `$FF`"
filed_from: "[Cony / Yoko board specification](../../crates/top-cart/src/nes/tier2/yoko.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3459 — Mapper 83: IRQ clock select bits

- System — `nes`
- Impact — low

## Question

Which data bits of register `$8318` make PPU A12 the clock of the IRQ counter?

## Why it matters

The register selects between CPU M2 and PPU A12. A program that writes a value with only some bits set
would get the wrong clock, and its IRQ would come at the wrong time.

## What the references say

- [INES Mapper 083](https://www.nesdev.org/wiki/INES_Mapper_083) (revision `24580`): `$00` selects M2 and
  `$FF` selects rising edges of PPU A12. The page says that the decisive bit is not known.
  `single-source`.

## How it could be settled

On the cartridge, write each single bit to `$8318` and count the IRQs with rendering off.

## Current implementation choice

Any value other than `$00` selects PPU A12.
