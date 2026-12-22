---
system: snes
component: "Physical ExLoROM boards"
question: "Which physical production boards, if any, wire the ExLoROM windows modeled by emulators?"
impact: medium
impact_note: "A ROMhack convention or patched header alone is insufficient to admit a hardware mapper to milestone 1."
---
# U-1579 — Physical ExLoROM boards

## Question

Which physical production boards, if any, wire the ExLoROM windows modeled by
emulators?

## Why it matters

A ROMhack convention or patched header alone is insufficient to admit a
hardware mapper to milestone 1.

## What the references say

Mesen2 and ares implement the same upper-window split for ExLoROM (consensus
emulator behavior). The reviewed PCB inventory did not establish a matching
production PCB.

## How it could be settled

Obtain a marked board and ROM hashes, then probe $00:8000, $80:8000, and the
SRAM aperture with distinct banks.

## Current implementation choice

Describe the map for identification and reject it in the milestone-1 loader.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
