---
system: md
component: "Cartridge mappers"
question: "Which ROM does the Codemasters SR16V7-2 two-game board enable at power-on, and what answers past the end of each chip?"
impact: low
impact_note: "one cartridge; the player reaches both games with the reset button"
filed_from: "[two-game board](../../crates/top-cart/src/reset_pair.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3631 — Codemasters two-game board: power-on selection and decode

## Question

1. Which of the two ROMs is enabled at power-on? Is it always the same one?
2. Does the power-on reset pulse itself toggle the flip-flop?
3. Do the 512 KiB and 1 MiB chips repeat through the cartridge window, or does
   the 7400 leave the rest of the window undriven?

## Why it matters

It decides which game starts first on the one cartridge known on this board. A
program that probes past the end of its ROM would see the answer to point 3.

## What the references say

The RetroShock PCB list records two mask ROMs, a 7400 and a 7474 on the board,
with a reset-triggered toggle of the ROM enables (`hw-measured`). It does not
give the power-on state or the gate inputs.

## How it could be settled

- Power the cartridge on several times, with short and long pauses, and note the
  game that starts.
- Trace the preset and clear pins of the 7474 and the inputs of the 7400.
- Read the window past 1 MiB with a dumper.

## Current implementation choice

The first chip of the image (512 KiB) starts at power-on, and each console reset
enables the other one. Past the end of the enabled chip nothing drives the bus.
