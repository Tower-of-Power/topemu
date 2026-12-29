---
system: arcade
component: "Mega Play 4-slot backplane and board PLDs"
question: "How do the $6600 slot-presence register, bios_banksel bits 1:0, and the undumped 315-5654 PAL16L8 implement 4-slot switching?"
impact: medium
impact_note: "multi-slot cartridge selection and full address decode verification"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6104 — Mega Play 4-slot multiplexing ($6600) and board PLD equations

## Question

How do `bios_banksel` (`CXD1095` #1 Port D bits 1:0), the `$6600` BIOS control/status register, and the six motherboard PLDs (`315-5661`, `315-5653`, `315-5651`, `315-5349A`, `315-5654`, `315-5655`) decode the four Mega Play cartridge slots, their per-slot 32 KiB instruction ROMs at `$300000`, and slot-empty detection?

## Why it matters

Mega Play cabinets hold up to four cartridges selectable from the BIOS menu. Current reference emulation supports only single-slot launches because `$6600` multi-slot detection and the decode logic inside `315-5654.ic33` (undumped) are incomplete.

## What the references say

MAME `megaplay.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 404–410, 534–547, 718–725, `single-source`) comments that `bios_banksel` bits 1:0 select the active slot and `$6600` bit 0 reflects extra slots (providing a commented-out test snippet), lists five brute-forced GAL/PAL dumps (`BAD_DUMP`) and one `NO_DUMP` (`315-5654.ic33`), and copies a single cartridge's instruction ROM into `$300000–$30FFFF` at init.

## How it could be settled

Dump `315-5654.ic33` (and verify the five other PLDs), trace `$6600` chip-select logic and slot-presence lines across all four cartridge connectors on a Mega Play board, and test BIOS slot enumeration with 1, 2, 3, and 4 populated slots.

## Current implementation choice

No driver yet. Support single-slot MAME-compatible sets (`mp_*`) first with explicit 4-slot multiplexing hooks prepared for verification once `$6600` and PLD decode equations are confirmed.
