---
system: a8
component: cartridge
question: "What bank or floating aperture is visible on the C026449 PCB before any writes to CCTL?"
impact: unrated
impact_note: "Software that enters the lower aperture before setting the latch may depend on the cold value."
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3357 — Alternate XEGS 64 KiB cold state

## Question

What bank or floating aperture is visible on the C026449 PCB before any writes to CCTL?

## Why it matters

Software that enters the lower aperture before setting the latch may depend on the cold value.

## What the references say

[Atari800 CART notes](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/DOC/cart.txt), DOC/cart.txt:1042–1058, describes an indeterminate latch and often an empty lower aperture. [Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:312–320,939–945, starts with L bank 0 and H bank 7. These are single-source claims about physical and emulated behavior respectively.

## How it could be settled

Record the first access to the lower aperture across repeated true cold starts using a distinguishable bank image.

## Current implementation choice

Expose bank 0 in L and bank 7 in H, following Altirra.
