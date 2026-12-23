---
system: a8
component: cartridge
question: "Which RAM-Cart revisions drive CCTL on reads, and how are the stock switch states reflected in the Double and 1–4 MiB latches?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3355 — RAM-Cart latch readback and switches

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

Which RAM-Cart revisions drive CCTL on reads, and how are the stock switch states reflected in the Double and 1–4 MiB latches?

## Why it matters

A loader can detect the board or select the wrong battery-backed module based on these inputs.

## What the references say

[Atari800 CART notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt), DOC/cart.txt:1370–1591, describes a readable small-board control latch and physical module selects. [Atari800 cartridge.c](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c), cartridge.c:90–111,1089–1111,1208–1249, omits default readback for 94–96 and has conditional stock/modified reads and address masks. [Altirra 4.40](https://virtualdub.org/altirra.html), cartridgetypes.cpp:115–139, has no entries for 94–102.

## How it could be settled

Measure driven bits and bank signatures for each switch combination and CCTL alias with an original board.

## Current implementation choice

Use the documented stock switch meanings for bank selection and Atari800's implemented read/write decode and default FF readback on 94–96.
