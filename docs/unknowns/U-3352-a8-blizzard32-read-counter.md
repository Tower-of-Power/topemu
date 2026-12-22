---
system: a8
component: cartridge
question: "Does a CCTL read increment the four-bank counter or immediately disable the cartridge?"
impact: unrated
impact_note: "A dummy or DMA read can hide the cartridge while startup code expects the next bank."
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3352 — Blizzard 32 KiB read counter

## Question

Does a CCTL read increment the four-bank counter or immediately disable the cartridge?

## Why it matters

A dummy or DMA read can hide the cartridge while startup code expects the next bank.

## What the references say

[Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:1512–1538,3014–3022, routes reads to immediate disable and writes to increment. [Atari800 CART notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt), DOC/cart.txt:923–935, and [MAME A8 cartridge devices at 83e7f7b5](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726/src/devices/bus/a800/cart), ultracart.cpp:83–104, advance on either access.

## How it could be settled

Cold-cycle between cases and issue reads and writes at each counter state while observing RD5 and the bank signature.

## Current implementation choice

Reads immediately disable, writes advance to the absorbing off state after bank 3.
