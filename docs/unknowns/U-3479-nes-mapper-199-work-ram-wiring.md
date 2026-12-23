---
system: nes
component: "Mapper `199`"
question: "How is the 32 KiB PRG-RAM of the Waixing `FS309` board wired, and does `$A001` protect it?"
impact: low
impact_note: "decides the byte order of a save file shared with other programs, and matters to a game that reads the RAM while it is protected"
filed_from: "[MMC3 board specification](../../crates/top-cart/src/nes/tier2/mmc3_boards.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3479 — Work RAM wiring of mapper 199

- System — `nes`
- Impact — low

## Question

The board shows 12 KiB of its 32 KiB PRG-RAM at `$5000` to `$7FFF`. Which part of the chip is
visible in each 4 KiB page? Does the `MMC3` register `$A001` disable or protect it?

## Why it matters

The order of the pages decides the layout of the save file. A game that relies on the protection
would behave differently.

## What the references say

- The [NESdev wiki page for mapper 199](https://www.nesdev.org/wiki/INES_Mapper_199) (revision `23199`)
  gives the size of the chip and the visible range. It does not give the address lines or the effect
  of `$A001`. `single-source`.

## How it could be settled

On a cartridge, fill `$5000-$7FFF` with a known pattern and read the RAM chip directly. Then write
`$00` to `$A001` and read `$5000` and `$6000`.

## Current implementation choice

`$6000-$7FFF` is the first 8 KiB of the chip and `$5000-$5FFF` the next 4 KiB. The RAM can always be
read and written.
