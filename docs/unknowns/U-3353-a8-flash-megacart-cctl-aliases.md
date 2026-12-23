---
system: a8
component: cartridge
question: "Which CCTL addresses physically read or write the bank latch of Flash MegaCart 4 MiB?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3353 — Flash MegaCart 4 MiB control aliases

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

Which CCTL addresses physically read or write the bank latch of Flash MegaCart 4 MiB?

## Why it matters

A broader alias can interfere with other CCTL devices or cause unexpected bank changes.

## What the references say

[Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:2223–2243,3236–3252, installs read and write handlers across the control page. [Atari800 CART notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt), DOC/cart.txt:975–990, and [Atari800 cartridge.c](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/cartridge.c), cartridge.c:1071–1077,1186–1192, restrict it to the first 32 addresses.

## How it could be settled

Write distinguishable values at D51F, D520 and D5FF, then read the latch at all three and confirm the mapped bank.

## Current implementation choice

Follow Altirra's full-page decode. Start on bank 254 and reserve FF as disable.
