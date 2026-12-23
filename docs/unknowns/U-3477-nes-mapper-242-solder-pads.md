---
system: nes
component: "Mapper `242`"
question: "What are the solder pad settings of the mapper `242` multi-game cartridges?"
impact: low
impact_note: "selects which menu a cartridge shows"
filed_from: "[Latch board specification](../../crates/top-cart/src/nes/tier2/latch_boards.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3477 — Solder pads of mapper 242

- System — `nes`
- Impact — low

## Question

One latch bit replaces PRG-ROM address lines A4–A0 with five solder pads. Which value do the pads have
on each released cartridge?

## Why it matters

The menu program reads PRG-ROM through the pads and picks one of up to 32 menus with it.

## What the references say

- The [NESdev wiki page for mapper 242](https://www.nesdev.org/wiki/INES_Mapper_242) (revision `19709`)
  describes the bit and its use. It gives no pad value for a cartridge. `single-source`.
- Neither the iNES nor the NES 2.0 header has a field for solder pads.

## How it could be settled

Read the pads on photos of the boards, or compare the menu that the cartridge shows with the menus in
its image.

## Current implementation choice

All pads read as `0`. Boards with work RAM ignore the bit.
