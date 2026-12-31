---
system: nes
component: "Fujiya Shiko Game Syu (mapper 170)"
question: "Which addresses does the protection of mapper 170 use, and what does it return?"
impact: low
impact_note: "one cartridge does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3916 — Mapper 170 protection registers

## Question

Which CPU addresses does this board decode apart from the ROM? What do they latch, and what does a
read return?

## Why it matters

The only known game on this board is Shiko Game Syu. Without the protection reply the program can
stop, or appear to work and fail later.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/INES_Mapper_170) has one sentence, which names the
  game (single-source). It gives no register, bank or read value.
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 32 KiB PRG-ROM, 8 KiB CHR-ROM and hard-wired mirroring (header evidence only). The ROM
  needs no banking, so the unknown part is the protection.
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Trace the board, or record the CPU bus of a cartridge while the program starts: addresses, data
and the select lines of the logic chips. A written description of the check by someone who read
the program is also enough.

## Current implementation choice

The loader refuses mapper 170 and names the board.
