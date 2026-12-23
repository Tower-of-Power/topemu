---
system: nes
component: "Mapper `240`"
question: "Which address decode does a mapper `240` cartridge use for its bank register?"
impact: low
impact_note: "matters only to code that writes to an address of the other board"
filed_from: "[Latch board specification](../../crates/top-cart/src/nes/tier2/latch_boards.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3463 — Register decode of mapper 240

- System — `nes`
- Impact — low

## Question

Two boards share mapper `240`. One selects its register when `(address & $E800) == $4800`, the other
when `(address & $E100) == $4100`. How can a loader tell which board an image needs?

## Why it matters

A write that only the other board decodes would change both banks.

## What the references say

- The [NESdev wiki page for mapper 240](https://www.nesdev.org/wiki/INES_Mapper_240) (revision `21944`)
  gives both decodes and names one game for each. `single-source`.
- The [NES 2.0 submapper list](https://www.nesdev.org/wiki/NES_2.0_submappers) has no entry for
  mapper `240`.

## How it could be settled

Log the writes of each game to `$4020-$5FFF`. If neither game writes to an address that only the other
board decodes, the union is safe for both.

## Current implementation choice

A write that matches either decode loads the register.
