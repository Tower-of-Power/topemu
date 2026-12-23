---
system: nes
component: "Mapper `105` (`NES-EVENT`)"
question: "Do the `MMC1` register at `$C000` and the 16 KiB PRG modes affect the first PRG chip and the timer on the `NES-EVENT` board?"
impact: low
impact_note: "matters only to software that uses register values the known cartridge does not need"
filed_from: "[NES-EVENT board specification](../../crates/top-cart/src/nes/tier2/event.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3475 — NES-EVENT: MMC1 pins that are still connected

- System — `nes`
- Impact — low

## Question

1. In 4 KiB CHR mode, does PPU A12 select between the `$A000` and `$C000` registers for the lines that
   control the PRG chip, the 32 KiB bank and the timer?
2. Does the `MMC1` output PRG A14 also reach the first PRG chip? If it does, PRG modes 2 and 3 can show
   one 16 KiB half of a 32 KiB bank in both CPU windows.

## Why it matters

In 4 KiB CHR mode with different values in the two registers, rendering would switch PRG banks and
reset the timer. In modes 2 and 3 the first chip would not appear as one 32 KiB bank for every value of
the `$E000` register.

## What the references say

- The [NESdev wiki page](https://www.nesdev.org/wiki/NES-EVENT) (revision `23388`) disagrees with
  itself. Its register description and the notes it quotes give the first chip as a 32 KiB switch and
  the `$C000` register as unused. A later remark says that PPU A12 is still connected to the `MMC1` and
  that PRG A14 is connected to both chips. The remark is `single-source`.
- [Kevin Horton's study](http://kevtris.org/mappers/nes_custom/NES_EVENT.html) says that two CHR bits
  select a 32 KiB bank and that `$C000–$DFFF` is not used. It does not mention these two pins.

## How it could be settled

Trace `MMC1` pins PRG A14 and CHR A12 (input) on the board.

## Current implementation choice

The first chip is always switched in 32 KiB banks. The `$C000` register keeps its value but has no
effect.
