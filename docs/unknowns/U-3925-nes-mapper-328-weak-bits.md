---
system: nes
component: "RT-01 test cartridge (mapper 328)"
question: "How do the unstable bits of the RT-01 EPROM behave, and where do the two areas end?"
impact: low
impact_note: "a test cartridge checks that two reads differ"
filed_from: "[RT-01 specification](../../crates/top-cart/src/nes/tier2/rt01.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3925 — RT-01 unstable EPROM bits

## Question

How often does each unstable bit read as one? Do the bits depend on the address, on the previous
byte or on the temperature? Do the areas have the exact limits $CE80-$CEFF and $FE80-$FEFF, and do
they repeat without CPU A14?

## Why it matters

The program adds up each area until the sum changes. If the bytes never change, it never
continues. Any sequence that changes passes this check, so the details affect only the values that
a user or a debugger sees.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_328) gives the two areas, the
  pattern 1111RR1R with R unstable, and the check of the program (single-source). It suspects a
  mirror mask of $BFFF without a confirmation.
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 16 KiB PRG-ROM and 2 KiB CHR-ROM (header evidence only).

## How it could be settled

Read each area of an original cartridge many times, at each mirror, and count the ones for each
bit and address.

## Current implementation choice

Reads from the two areas and from their mirrors without A14 return the steady bits and three bits
of a hash of a saved read counter. The sequence is deterministic: it repeats after a console reset
and after a state restore, and a debugger peek does not advance it.
