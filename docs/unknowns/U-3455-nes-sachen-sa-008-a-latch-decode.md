---
system: nes
component: "Mapper `148` (Sachen `SA-008-A`)"
question: "Which CPU addresses load the bank latch of the Sachen `SA-008-A` board: `$8000-$FFFF` or only one 8 KiB window?"
impact: low
impact_note: "matters only to a Sachen game that writes ROM space outside the window"
filed_from: "[Tier-2 board specification](../../crates/top-cart/src/nes/tier2.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3455 — Sachen SA-008-A latch address decode

- System — `nes`
- Impact — low

## Question

Mapper `148` covers two boards. The Tengen `800008` latch loads on any write to `$8000–$FFFF`. Does the
Sachen `SA-008-A` latch decode a narrower range, and which one?

## Why it matters

Both boards have the same mapper number and submapper `0`, and the same ROM sizes are possible on
both. If the decode differs, a loader cannot select the right one from the header. A Sachen game that
writes to ROM space outside the narrow window would change banks on the wide decode only.

## What the references say

- The [NESdev wiki page for mapper 148](https://www.nesdev.org/wiki/INES_Mapper_148) (revision `24534`)
  gives the mask `$8000` for the mapper and says that the `SA-008-A` uses a mask of `$E000`. It does
  not state the address that is compared with the mask. `single-source`.
- [Kevin Horton's study](http://kevtris.org/mappers/tengen/800008.html) covers only the Tengen
  `800008` board and gives `$8000–$FFFF`.

## How it could be settled

Trace the address inputs of the latch decoder on an `SA-008-A` board, or write a distinct bank number
in each 8 KiB window of ROM space on such a cartridge and read back the selected bank.

## Current implementation choice

Both boards decode `$8000–$FFFF`. A game that writes only inside the narrow window behaves the same.
