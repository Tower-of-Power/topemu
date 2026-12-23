---
system: nes
component: "Mapper `86` (Jaleco `JF-13`)"
question: "Which value do the `JF-13` registers latch when the CPU writes to their copies at `$E000-$FFFF`?"
impact: low
impact_note: "matters only to code that writes to ROM space at `$E000-$FFFF`"
filed_from: "[Jaleco board specification](../../crates/top-cart/src/nes/tier2/jaleco.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3466 — Data latched by the JF-13 register copies

- System — `nes`
- Impact — low

## Question

The registers at `$6000–$7FFF` also respond at `$E000–$FFFF`, because `/ROMSEL` is high while M2 is
low. Is the CPU write value already on the data bus when that part of the cycle ends, or does the
latch take another value?

## Why it matters

A write to `$E000–$EFFF` changes both banks. A game has no reason to write there, but a stray write
would select a bank that depends on the answer.

## What the references say

- The [NESdev wiki page for mapper 86](https://www.nesdev.org/wiki/INES_Mapper_086) (revision `24513`)
  says that copies of the registers are present there and gives the cause. It does not give the
  latched value. `single-source`.
- The [page for mapper 38](https://www.nesdev.org/wiki/INES_Mapper_038) describes the same flaw and
  calls a bank switch "very likely".

## How it could be settled

On a `JF-13` board, write each bank number to `$E000` over ROM bytes with other values, and read back
the selected bank. Repeat on several consoles.

## Current implementation choice

The copies latch the CPU write value, with no bus conflict.
