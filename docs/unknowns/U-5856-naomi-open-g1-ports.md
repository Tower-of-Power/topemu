---
system: arcade
component: "NAOMI G1 board ports"
question: "What does the host read at a G1 port when the board behind it is absent?"
impact: medium
impact_note: "The boot ROM finds the optional boards this way"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5856 — NAOMI G1 ports with no board

## Question

The ports at `005F7018` to `005F7028` belong to a communication board, `3C` to
`4C` to a DIMM board, and `50` to `5C` and `6C` to `74` to a multiboard link.
What does the host read there when the board is absent? Is it a level of the bus
or the last value on it?

## Why it matters

The boot ROM reads `005F703C` and takes any value other than `FFFF` as a DIMM
board. It then stops with error 22 if that board does not answer. Games can look
for a communication board in the same way.

## What the references say

Revisions are those of the
[pinned references](../research/naomi/README.md#references).

- MAME `src/mame/sega/naomibd.cpp:63–75,201–205`: all ports of a cartridge
  without a function read `FFFF`. `src/mame/sega/naomi.cpp:1300` always has a
  communication board, so it says nothing about an absent one.
- Flycast `core/hw/naomi/naomi_cart.cpp:878–940`: `FFFF` too, with three
  exceptions. `4C` reads `7FFF`, and two multiboard ports read 1. Without a
  communication board, its ports read `FFFF` (`naomi.cpp:85–101`). An empty
  connector reads `FFFF` at each port.

The value `FFFF` at `3C` is `consensus`, and the boot ROM agrees with it.
Neither reference documents a measurement.

## How it could be settled

On a cabinet with a ROM cartridge and no other board, read each port after
different values on the bus, by word and by long word.

## Current implementation choice

A port that no part drives reads `FFFF`, on each type of cartridge and on an
empty connector. The value does not depend on earlier bus cycles.
