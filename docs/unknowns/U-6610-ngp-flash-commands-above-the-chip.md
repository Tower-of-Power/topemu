---
system: ngp
component: "Flash commands above a small chip"
question: "What does a 4 or 8 Mbit chip do with a program, erase or protect cycle at an address above its size?"
impact: low
impact_note: only matters for a game that writes past the chip it shipped on
---
# U-6610 — Flash commands above a small chip

## Question

The first cartridge window is 2 MiB. A 4 Mbit chip decodes 19 address lines and an 8 Mbit chip 20, so the higher lines of the window have no pin on the chip. When a program, block-erase or protect cycle names an address above the chip, does the chip act on the address modulo its size, or does the cartridge block the cycle?

## Why it matters

If the address wraps, a program at `$F8000` on a 4 Mbit chip changes `$78000`. If the cycle is blocked, nothing changes and the game polls until its own limit.

## What the references say

- No board photograph, schematic or test of a retail 4 or 8 Mbit cartridge was found that shows what happens to the upper address lines. The Toshiba datasheet in [the flash spec](../../crates/top-cart/src/ngp/mod.rs) covers a 16 Mbit part, which uses the whole window.
- If the lines are simply not connected, wrapping follows, because the chip cannot tell the two addresses apart. That is an inference and not a source.
- ares (commit `99a40a48677075c4b6b120ef69c656fe48fbed98`, `ares/ngp/cartridge/flash.cpp`) repeats the array for reads and drops program, erase and protect targets outside the block map. Its own comment says the behaviour for invalid blocks is unknown.
- MAME (commit `a0748c32975b462af947cf19588c40a3b03acc77`, `src/mame/snk/ngp.cpp`, `flash_w`) masks a block-erase address above `$70000` on a 4 Mbit chip, so most of those erases wrap. It programs the unmasked offset, which is separate storage above the chip.

## How it could be settled

On a real 4 Mbit cartridge whose contents are backed up, erase the save block, program one byte at its address plus `$80000`, then read both addresses. A continuity check between the cartridge edge and the chip for A19 and A20 also answers it.

## Current implementation choice

The ares rule: reads repeat, and program, erase and protect targets outside the block map have no effect on the array. A rejected erase still acknowledges once. The test `smaller_arrays_repeat_for_reads_only` in `crates/top-cart/src/ngp/flash.rs` holds it.

This is not what changed block `$50000` in the report behind #5455. The World Color BIOS computed that address itself, because it does not check the block number (flash spec §6).
