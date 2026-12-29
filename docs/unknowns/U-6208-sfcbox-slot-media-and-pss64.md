---
system: arcade
component: "Super Famicom Box media and KROM revisions"
question: "What is the PSS-64 ROM socket order, KROM 2.00 banking/mapping, GROM directory layout and alternate attract ROM status?"
impact: medium
impact_note: "Affects deterministic ROM assembly and boot compatibility across KROM 1.00, KROM 2.00 and PSS-61..64."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6208 — Super Famicom Box media and KROM revisions

## Question

What is the verified socket order on `PSS-64` (`shvc-m4-0` vs `shvc-8x-1`),
how does `KROM 2.00` (128 KiB) bank and differ from `KROM 1.00` (64 KiB), what
is the exact `GROM1-1..GROM4-1` directory/header layout (and `GROM3-1` vs
`GROM1-3` naming), and does a second `ATROM` revision exist?

## Why it matters

ROM assembly under ADR-0075 must map each member to its physical socket
without guessing byte order, and `KROM 2.00` doubles `KROM 1.00`'s size
(`128 KiB` vs `64 KiB`), requiring verified `HD64180` MMU decoding.

## What the references say

- `single-source` (MAME `sfcbox.cpp:20–21,61,184–187,516–582`): lists
  `KROM 2.00` (`128 KiB`) and `KROM 1.00` (`64 KiB`) in a `128 KiB` region,
  notes a possible alternate attract ROM ("Kirby holding a coin"), and flags
  `pss64` with `"Possibly reverse order"` between `shvc-m4-0.rom3` and
  `shvc-8x-1.rom1`.
- `single-source` (`fullsnes.htm:23991–24052`): lists only `KROM 1`
  (`64 KiB`), documents `GROM` offsets `[0000h]` ROM count, `[0001h]` size
  shift, `[0004h].1` DSP flag, `[0008h]` pointers and socket IDs, notes
  `GROM3-1` is conventionally misnamed `GROM1-3`, and suspects the alternate
  GUI may be a configuration setting.

## How it could be settled

Inspect a physical `PSS-64` PCB (`ROM1`/`ROM3` labels and traces), dump a
`PU 0871-101` board fitted with `KROM 2.00`, and verify the `GROM` directory
bytes on all four carts (`PSS-61..PSS-64`).

## Current implementation choice

No SFC Box driver yet. Keep `KROM 1.00` and `KROM 2.00` as distinct selectable
firmware revisions, bind every cartridge socket explicitly by hash in
`top-arcade`, and flag `pss64` socket order as unverified until confirmed.
