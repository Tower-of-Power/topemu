---
system: a8
component: cartridge
question: "Which chip and command/status timing apply to each board revision, especially SIC! units with Winbond flash?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1813)"
---
# U-3354 — MaxFlash and SIC! chip profiles

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

Which chip and command/status timing apply to each board revision, especially SIC! units with Winbond flash?

## Why it matters

The wrong ID, unlock mask or erase geometry can make a flasher fail or erase the wrong part of the virtual image.

## What the references say

[Altirra Hardware Reference Manual](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf), pp. 187 and 191, lists several MaxFlash parts and mentions Winbond 29C020 for SIC!. [Altirra 4.40](https://virtualdub.org/altirra.html), cartridge.cpp:2907–2982,3070–3117, defaults to AMD parts and offers alternatives. MAME at 83e7f7b5, maxflash.cpp:96–115, substitutes a single Intel chip for the two-chip 1 MiB board.

## How it could be settled

Read the markings and software ID of owned boards, then record status pulses and erase geometry with a disposable test sector.

## Current implementation choice

Use the pinned Altirra default profiles and leave hardware variants explicit. Tier 1 keeps the arrays read-only.
