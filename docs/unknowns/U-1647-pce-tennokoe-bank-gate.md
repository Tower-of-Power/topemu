---
system: pce
component: "Tennokoe Bank card gates"
question: "Which addresses, values and transitions enable the SRAM on the Tennokoe Bank card, and what are the exact ROM and SRAM aliases?"
impact: medium
---
# U-1647 — Tennokoe Bank card gates

## Question

Which addresses, values and transitions enable the SRAM on the Tennokoe Bank card, and what are the exact ROM and SRAM aliases?

## Why it matters

Affects copying to and from the four saved-game slots, including recovery after reset.

## What the references say

MAME guesses a nonzero open/zero close strobe at offset zero of pages 78–7F and repeats 8 KiB through pages 40–47. ares models its RAM-board aperture at 40–43 without this gate. The Nicole Express teardown establishes 8 KiB and four slots. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Observe SRAM chip enable and writes during the original menu copy operations, then probe other page/offset/data combinations and cold reset.

## Current implementation choice

Start from MAME, including restore of a closed gate on reset. Run the card program to perform the copies.

A short image explicitly fitted as Tennokoe Bank has no complete seed block
at $8800–8FFF. Its blank SRAM stays all FF.
