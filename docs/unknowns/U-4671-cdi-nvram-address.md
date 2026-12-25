---
system: cdi
component: "CD-i battery RAM"
question: "At which address does the Mono-I board decode its 8 KB battery RAM and clock, which part is fitted per model, and what are the contents of a factory-fresh part?"
impact: high
impact_note: "the system ROM reads it at boot; some ROMs show nothing until it is initialised"
filed_from: "[CD-i board](../../crates/top-cdi/src/board.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4671 — Battery RAM address, part and initial contents

## Question

At which address does the Mono-I board decode its 8 KB battery RAM and clock, which part is
fitted per model, and what are the contents of a factory-fresh part?

## Why it matters

The ROM checks the stored settings and the clock early. Without the device at the right address
the player may refuse to start or reset its settings at every boot.

## What the references say

Player comparisons list 8 KB of non-volatile RAM on Mono-I and 32 KB on some later models, and
name timekeeper RAM parts (write-up). The Green Book requires at least 8 KB (official). One
emulator's documentation notes that a later system ROM shows no picture until a first run has
initialised the RAM (single source). No documentation-class source read in this session gives
the address or the stored format.

MAME, `src/mame/philips/cdi.cpp:92-113` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) decodes an 8 KB
timekeeper at `0x320000–0x323FFF`, one byte per word on the upper data lines. The contents of
a factory-fresh part are not described there.

## Current behaviour

`board::decode` follows the reference range. A new part is all zero with its oscillator stopped.

## How to resolve

Read the Mono-I service-manual memory map; the stored format follows from the operating system's
non-volatile file manager documentation.
