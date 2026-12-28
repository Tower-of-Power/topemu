---
system: neogeo
component: "Bootleg FIX and sprite ROM wiring"
question: "How do garoubl and mslug3b6 route FIX data and decode the S ROM, and where does garoubl invert the sprite half-tile selection?"
impact: low
impact_note: "Two unqualified cartridges with separate 128 KiB FIX ROMs"
filed_from: "[Bootleg graphics specification](../../crates/top-content/src/neogeo/bootleg.rs) (#972)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2441 — Neo Geo bootleg graphics wiring

## Question

Do the effective bit permutations come from the board traces, logic on the
cartridge or dump ordering? Does either board respond above 128 KiB of S?

## Why it matters

A 256 KiB prepared region with a zero tail and a 128 KiB region have
different hashes even when the displayed tiles agree. A dump permutation
alone cannot establish what an unpopulated address returns.

## What the references say

The [module references](../../crates/top-content/src/neogeo/bootleg.rs)
are single-source (MAME). References 3 and 4 describe the observable FIX
bit exchange and the sprite half-tile exchange on `garoubl`. References 1
and 6 agree on the S member size but reserve different region lengths.
Neither layout establishes an electrical mirror or a pull level.

## How it could be settled

Trace the FIX data and address lines and chip enable on each board. Compare
the two halves of a known sprite tile with the ROM output on `garoubl`,
accounting for the two byte lanes. Check whether any FIX access can select
the upper half and measure the ROM response if so.

## Current implementation choice

Normalize the assembled graphics in the importer. Preserve the software
list's zero padding and ordinary unbanked FIX selection. Keep both sets
listed-only pending independent content, boot and device qualification.
