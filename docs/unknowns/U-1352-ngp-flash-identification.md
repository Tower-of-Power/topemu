---
system: ngp
component: "Flash identification"
question: "Which retail revisions use each ID pair, and how do array/ID aliases and absent selects read?"
impact: medium
impact_note: wrong topology or sector geometry can lose saves
---
# U-1352 — Flash identification

## Question

Which manufacturer/device pairs, connector address aliases and fitted chip maps occur by retail revision? What values are returned by ID offsets 2 and 3, by reads above a small array, and by reads when CS1 is absent?

## Why it matters

An incorrect geometry changes the address and extent of an erase, and a false presence result exposes storage the real cart lacks.

## What the references say

The sources in [the flash spec](../../crates/top-cart/src/ngp/mod.rs) distinguish the ares/MAME/RACE Toshiba consensus, the hardware reader’s Samsung size table, and MAME’s report of Sharp BIOS recognition. ares masks command addresses to 15 bits, RACE masks to 16 bits, and MAME tests exact offsets. The cartridge reader uses shorter connector addresses. ares returns zero for a missing chip and uses a different alias map in ID mode from MAME and RACE.

## How it could be settled

Archive board photographs, base image hashes, select and address traces, and full autoselect response maps from 4, 8 and 16 Mbit carts and a dual 16 Mbit cart. Check high address bits individually and repeat with CS1 unpopulated.

## Current implementation choice

Use the profile resolution and ares alias/missing-select baseline in the spec. Keep an ambiguous geometry read-only.

Implemented in `crates/top-cart/src/ngp/flash.rs` (CART1, #335): the explicit chip map, then the catalogue by image hash (one entry, #5455), then retail length defaults. A 4 MiB image maps two writable chips only when its second half differs from the first and is not a constant fill. Anything else above 2 MiB maps read-only with a diagnostic. Autoselect offsets 2 and 3 report `$02`/`$80` for the known SNK ID pairs and `$FF` for any other supplied pair. A read of an absent select returns `$00`.
