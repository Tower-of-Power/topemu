---
system: nes
component: "Mapper `47` (Nintendo `NES-QJ`)"
question: "Does a console reset clear the outer bank latch of the `NES-QJ` multicart board?"
impact: low
impact_note: "decides whether the reset button returns to the game menu"
filed_from: "[Tier-2 board specification](../../crates/top-cart/src/nes/tier2.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3462 — NES-QJ outer latch and console reset

- System — `nes`
- Impact — low

## Question

The `NES-QJ` board (Mapper `47`) keeps its 128 KiB block number in a `74HC161`. Does the lockout
chip's reset line drive the clear input of this latch, as it does on the board of Mapper `37`?

## Why it matters

If the line clears the latch, the reset button always returns to block 0. If it does not, a reset
starts from the vectors of the block that was selected last. The value of the latch at power-on
depends on the same connection.

## What the references say

- The [NESdev wiki page for mapper 047](https://www.nesdev.org/wiki/INES_Mapper_047) (revision `4284`)
  describes the register and does not mention a reset.
- The [NESdev wiki page for mapper 037](https://www.nesdev.org/wiki/INES_Mapper_037) (revision `24657`)
  says that the lockout chip's reset line clears the latch of that board, through one gate of a
  `74HC00`. `single-source`, for the other board.
- [Kevin Horton's NES-QJ study](http://kevtris.org/mappers/nes_custom/NES_QJ.html) lists the MMC3 and
  the `74HC161`, and no `74HC00`. It says that the `74HC161` shares a blob with the lockout chip, and
  does not describe the clear input.

## How it could be settled

On a front-loading console, select the game in block 1, press reset, and see whether the menu
returns. A continuity test between the lockout chip and pin 1 of the `74HC161` is not practical,
because both dies are under epoxy.

## Current implementation choice

The latch keeps its value on a console reset, like the latches of the other boards, and is `0` at
power-on.
