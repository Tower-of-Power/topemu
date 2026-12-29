---
system: arcade
component: "CoJag DRAM and SRAM decode"
question: "How do unpopulated DRAM banks and R3041 mainram/mainram2 behave across A053538 and A055451 revisions?"
impact: medium
impact_note: "GUTS POST RAM test and Vicious Circle"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6131 — Populated DRAM banks and R3041 private SRAM sizing

## Question

What are the exact populated sizes, mirror masks, and unpopulated-bank read/write responses for TOM shared DRAM (`000000–7FFFFF` / `04000000–047FFFFF`) and R3041 private SRAM (`10000000` `mainram` and `12000000` `mainram2`) across board revisions?

## Why it matters

GUTS self-test probes DRAM and private SRAM sizing at power-up, and *Vicious Circle* executes out of `12000000` (`mainram2`). Exposing unpopulated DRAM as writable RAM or mis-sizing `mainram` can mask aliasing bugs or fail POST memory sizing.

## What the references say

M1 51–52, 158–161, 231–236 record 8× `TMS45160DZ-70` (4 MiB in banks 0–1; banks 2–3 unpopulated) on `A053538`, 12× `HM514260CJ7` (6 MiB) and 4× `IDT71256` (128 KiB SRAM) on `A055451`. Yet M1 20, 1121, 1140–1141, 1155, 2491 maps the full 8 MiB `sharedram` on both boards, 512 KiB `mainram` at `10000000–1007FFFF`, and 1 MiB `mainram2` at `12000000–120FFFFF` (with a TODO to unmap unused RAM per game). All `single-source (MAME)`.

## How it could be settled

Inspect the address-decode PAL/GAL/CPLD equations or TM-405 schematics for `A053538` and `A055451`, and log GUTS memory-sizing probes on both boards and on a *Vicious Circle* board.

## Current implementation choice

No driver yet. Plan tracks board-recipe DRAM/SRAM capacities explicitly rather than hardcoding a single size.
