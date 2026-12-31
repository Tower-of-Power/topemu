---
system: nes
component: "Keyboard Transformer (mapper 329)"
question: "How does the Keyboard Transformer cartridge present PC keyboard data to the CPU?"
impact: low
impact_note: "one cartridge does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3918 — Keyboard Transformer interface

## Question

At which addresses does the CPU read the PC/AT keyboard that plugs into this cartridge? What is
the serial or parallel format, is there an IRQ, and how does the CPU acknowledge a byte?

## Why it matters

The program is a modified Family BASIC. Without its keyboard it cannot be used.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_329) identifies the cartridge and
  UNIF board UNL-Transformer (single-source). It gives no address and no protocol.
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 32 KiB PRG-ROM, 8 KiB CHR-ROM and 8 KiB PRG-RAM (header evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Trace the board between the keyboard socket and the CPU bus. Record the bus while known keys go
down and up.

## Current implementation choice

The loader refuses mapper 329 and names the board. A mount without the keyboard would look
supported and accept no input.
