---
system: arcade
component: "NAOMI DIMM media board"
question: "What does the DIMM board program do when it starts with a valid game in memory, and what does the host read from the mailbox?"
impact: medium
impact_note: "GD-ROM sets start with their game already loaded"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5855 — NAOMI DIMM warm start

## Question

What does the program of the DIMM board do when it starts and finds a valid
game in its battery-kept memory? Which mailbox values and interrupts does the
host see before the first request, and how does the game memory wrap when the
game is smaller than the installed modules?

## Why it matters

The fast start of a GD-ROM set puts the game in the memory and runs nothing on
the board. A host program that expects an answer in the mailbox, a check of the
memory or a busy period would behave in another way on a cabinet.

## What the references say

Each source is `single-source`. Revisions are those of the
[pinned references](../research/naomi/README.md#references).

- MAME `src/mame/sega/naomigd.cpp:507–530,572–640`: the mailbox latches start at
  `FFFF` and host writes change them. With no board program running, nothing
  answers. `:1006–1066`: the memory is the file, and the address wraps at the
  next power of two.
- Flycast `core/hw/naomi/naomi_cart.cpp:878–899,944–963`: with its network
  option off, the mailbox reads `FFFF`, the status register reads `7FFF`, and
  writes have no effect.

Neither reference documents a measurement of the board.

## How it could be settled

Load a synthetic disc on a cabinet, switch the power off and on, and record the
mailbox, the interrupt lines and the G1 reads from the first host access. Read
past the end of the game, up to 512 MiB. The low-level board model
(`top-arcade-naomi`, `dimm`) can give the same trace later: today it always
starts with an empty memory, so it first needs a start with a kept one.

## Current implementation choice

`dimm::retained` reads `FFFF` from the whole mailbox and ignores host writes. It
holds the game in whole sectors of 2,048 bytes, wraps at that size rounded up to
a power of two, and reads zeros only past the last sector.
