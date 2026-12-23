---
system: nes
component: "Mapper `92` (Jaleco `JF-17` variant)"
question: "Does the mapper `92` board have bus conflicts, and which PRG bank is at `$C000` after power-on?"
impact: low
impact_note: "wrong only if a game writes over a different ROM byte, or if its first bank has no reset vector"
filed_from: "[Jaleco board specification](../../crates/top-cart/src/nes/tier2/jaleco.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3465 — Mapper 92 bus conflicts and power-on bank

- System — `nes`
- Impact — low

## Question

Does the PRG-ROM drive the data bus during a register write on the mapper `92` board? Which PRG bank
does its latch select at `$C000–$FFFF` after power-on?

## Why it matters

A bus conflict changes the latched bank when the value and the ROM byte differ. The CPU vectors are in
the switched window on this board, so the power-on bank supplies the reset vector.

## What the references say

- The [NESdev wiki page for mapper 92](https://www.nesdev.org/wiki/INES_Mapper_092) (revision `4687`)
  says that the mapper is identical to mapper `72` except for the PRG layout. It does not mention bus
  conflicts or the power-on state. `single-source`.
- The [page for mapper 72](https://www.nesdev.org/wiki/INES_Mapper_072) (revision `24541`) states bus
  conflicts, and does not give a power-on state.

## How it could be settled

Check on a board whether the PRG-ROM enable depends on R/W. Read the first bytes at `$C000` after
several cold starts, or trace the clear input of the PRG latch.

## Current implementation choice

Bus conflicts apply, as on mapper `72`. The bank latches and the strobe levels start at `0`.
