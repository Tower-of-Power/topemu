---
system: nes
component: "Golden Key (mapper 442)"
question: "Which registers does the Golden Key educational computer cartridge have?"
impact: low
impact_note: "the educational computer does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3920 — Golden Key educational computer

## Question

Which registers select the 512 KiB of PRG-ROM, the pattern mode and the mirroring? Which inputs,
such as the keyboard and a tape, go through the cartridge?

## Why it matters

The software uses banks from the start, so a guess changes the first code that runs.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_442) has one sentence, which names
  the cartridge (single-source).
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 512 KiB PRG-ROM, 8 KiB PRG-RAM and 8 KiB CHR-RAM (header evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Trace the board, then record the PRG address lines after each register write. Repeat the test for
the pattern RAM lines during a text screen.

## Current implementation choice

The loader refuses mapper 442 and names the board.
