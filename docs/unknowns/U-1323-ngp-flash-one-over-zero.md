---
system: ngp
component: "Cartridge flash"
question: "How does each retail flash chip end a program that asks for a 1 over a 0?"
impact: medium
impact_note: "the start-up test of the World Color BIOS polls for the result"
filed_from: "[Flash specification](../../crates/top-cart/src/ngp/mod.rs) (issue #4286)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1323 — Flash program of a 1 over a 0

## Question

When a byte program asks for a 1 in a cell that holds a 0, does the chip return to array reads with old AND data, or does it raise DQ5 and stay in status mode until a reset? After how long? Is the answer the same for Toshiba, Samsung and Sharp chips, and for 4, 8 and 16 Mbit?

## Why it matters

The World Color BIOS makes such a program each time the logo ends, on a cartridge whose top block it tests. For a Toshiba chip it waits without a time limit. A model that gives neither result keeps the console on the logo (#4286).

## What the references say

- **World Color BIOS** (SHA-1 `edc13192054a59be49c6d55f83b70e2510968e86`, disassembly at `$FF3013`–`$FF307E`): it programs `$AA`, then `$55`, and polls for `$00` or DQ5. Maker ID `$98` has no time limit, the others do. After DQ5 it resets the chip and checks for `$00`. It accepts both results. High confidence for the code, none for which result a chip gives.
- **NGPC Dev Wiki**, Storage and Saves §5.0c: on one 16 Mbit cartridge, about 18 seconds of polling showed no DQ5, and the cell held old AND new. It says that `$F0` frees a chip stuck on such a program. Single source. Its poll waits for the requested byte, so it cannot tell a busy chip from one that is done.
- **Toshiba TC58FVT160/B160A datasheet**, "Auto Program Mode" and "DQ5": the program fails, DQ5 outputs 1, and a reset is required. Official, for a commodity part with other IDs and command addresses.
- **Samsung and Sharp chips**: nothing was found for the chips of retail cartridges.

## How it could be settled

On a cartridge of each maker and density, program `$AA` and then `$55` into one erased byte from work RAM with interrupts masked, and log about 100 ms of raw reads of that byte.

## Current implementation choice

Every maker, density and select ends the program with old AND data after the ordinary program time, or at once where no time is measured. DQ5 stays clear. The BIOS test accepts this result for every maker ID.
