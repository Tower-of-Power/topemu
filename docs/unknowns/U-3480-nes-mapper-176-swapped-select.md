---
system: nes
component: "Mapper `176` submapper 2"
question: "Which writes to `$8000` does the Waixing `FS005` / `FS006` chip swap?"
impact: medium
impact_note: "a wrong rule puts two PRG-ROM banks in the wrong windows, and a game crashes"
filed_from: "[8025 enhanced MMC3 specification](../../crates/top-cart/src/nes/tier2/enhanced_mmc3.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3480 — Swapped bank select of mapper 176.2

- System — `nes`
- Impact — medium

## Question

The chip exchanges `MMC3` registers 6 and 7 for some values written to `$8000`. Is it only for the
values `$46` and `$47`, or for every value that selects register 6 or 7? Does the extended mode
change it?

## Why it matters

Registers 6 and 7 hold the switchable PRG-ROM banks. The wrong rule exchanges the two banks.

## What the references say

- The table of submappers in the [NESdev wiki page for mapper 176](https://www.nesdev.org/wiki/INES_Mapper_176) (revision `24008`) has a column named "$46/47". It says "swapped" for
  submapper 2 and "normal" for the others. The text does not explain the column. `single-source`.

## How it could be settled

On an `FS005` or `FS006` cartridge, write `$06`, `$07`, `$46`, `$47`, `$86` and `$C6` to `$8000`, each
followed by a different bank number to `$8001`, and read back the selected PRG-ROM banks. Do it with
the extended mode off and on.

## Current implementation choice

Only the exact values `$46` and `$47` are exchanged, in both modes.
