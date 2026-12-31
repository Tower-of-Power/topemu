---
system: nes
component: "Kkachi karaoke (mapper 517)"
question: "What is the protocol of the microphone converter at $6000 and $6001 of mapper 517?"
impact: low
impact_note: "one cartridge does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3921 — Kkachi karaoke microphone converter

## Question

What do reads and writes at $6000 and $6001 mean? Is the converter serial or parallel, how long
does a conversion take, and which bit says that it is complete? Which address lines take part in
the decode?

## Why it matters

The game is a karaoke title that measures the voice of the singer. A program that waits for the
end of a conversion stops if the bit has the wrong level.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_517) describes PRG banking like
  UNROM without bus conflicts, and a converter at $6000 and $6001 that is different from the one
  of mapper 515 (single-source). It gives no bit layout.
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 512 KiB PRG-ROM and 8 KiB CHR-RAM (header evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Identify the converter from the board and use its data sheet. Then record $6000 and $6001 while
the microphone input has known levels.

## Current implementation choice

The loader refuses mapper 517 and names the board. The banking alone is documented. A mount with
invented converter values could stop the program without any message.
