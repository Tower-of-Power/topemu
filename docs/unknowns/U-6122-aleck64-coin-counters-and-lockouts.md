---
system: arcade
component: "Aleck 64 coin counters and lockouts"
question: "How are coin meter/lockout outputs driven, when are boot coin/test inputs sampled, and is credit/bookkeeping RAM on the motherboard or cartridge?"
impact: medium
impact_note: "affects operator menus, coin accounting, and ADR-0070 save scoping"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6122 — Aleck 64 coin counters, lockouts, and credit retention

## Question

Which register bits drive the JAMMA coin meter(s) and lockout coil(s), what is
their polarity/readback behaviour, when are coin/test switches sampled during
cold boot, and do credits/bookkeeping persist in motherboard NVRAM or only in
cartridge EEPROM/SRAM?

## Why it matters

ADR-0070 distinguishes cabinet-scoped storage (persisting across cartridge
swaps) from cartridge-scoped storage. Incorrect save scoping loses or leaks
settings between games.

## What the references say

- No reviewed primary source or PCB schematic established dedicated motherboard
  battery RAM separate from the cartridge EEPROM/SRAM, nor verified coin meter
  and lockout register bit definitions.

## How it could be settled

Inspect E90/E92 PCBs for a motherboard battery/NVRAM/EEPROM IC, trace coin
meter transistor drivers back to their latch IC, and test bookkeeping across
cartridge swaps on real hardware.

## Current implementation choice

No driver yet. Record output latch edges without physical actuation and scope
saves conservatively until verified.
