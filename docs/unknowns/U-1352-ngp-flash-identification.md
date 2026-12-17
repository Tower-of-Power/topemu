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
