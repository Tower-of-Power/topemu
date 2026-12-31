---
system: arcade
component: "NAOMI M2 board, address bit 30"
question: "What does an M2 board without a 315-5881 answer when bit 30 of the cartridge address is set?"
impact: low
impact_note: "Programs that look for the protection device on a board that has none"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5846 — NAOMI M2 address bit 30 without a 315-5881

## Question

Bit 30 of the cartridge address selects the `315-5881` and its RAM in place of
the ROM. Some M2 boards have no `315-5881`. What do they do with this bit?

1. Does a PIO read give the ROM, a constant, or the last value of the bus?
2. Does a DMA with this bit complete?
3. Is the RAM of the device still there and writable?

## Why it matters

A program can write to the device and read it back to find the type of its
board. A wrong answer sends it to code for another board.

## What the references say

Each source is `single-source`, at the revisions of the
[pinned references](../research/naomi/README.md#references).

- MAME, `src/mame/sega/naomim2.cpp` (`board_get_buffer`, `board_write`): each M2
  board has the device, also when the game has no key. A read of `0x4001FFFE`
  gives decrypted data. All other reads with this bit, DMA included, stop the
  emulator with an error. Writes with bit 17 set go to a RAM.
- Flycast, `core/hw/naomi/naomi_cart.cpp` (`M2Cartridge`): other reads give 0,
  and writes with bit 17 set go to a RAM. The pointer for a DMA ignores this
  bit, so the ROM answers.

Neither describes a board on which the part is missing.

## How it could be settled

On a board without the part, write a pattern through the window with bits 30
and 17 set and read it back by PIO and by DMA. Compare with the ROM at the same
offset. Repeat after different values on the bus.

## Current implementation choice

Reads by PIO and by DMA give all ones, as for an empty socket. Writes are
dropped. A DMA completes.
