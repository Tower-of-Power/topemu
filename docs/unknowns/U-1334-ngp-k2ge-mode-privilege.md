---
system: ngp
component: "K2GE mode privilege"
question: "Which signal authenticates a MODE write, and how do foreign BIOS pairings behave?"
impact: medium
impact_note: "accurate K1GE compatibility mode"
---
# U-1334 — K2GE mode privilege

## Question

Which signal authenticates a MODE write, and how do foreign BIOS pairings behave?

## Why it matters

A raw cartridge write must not accidentally force a retail Color game into compatibility mode. Foreign firmware can set different OS and video state.

## What the references say

SNK K2GE §4-9 says MODE is privileged. The Color World firmware changes the $87F0 latch around MODE writes in VECT_GEMODESET. MAME `k1ge.cpp:123–128` requires $87F0=$AA. ares `cpu/cpu.hpp:35–44` and `kge/memory.cpp:174–178` require execution in BIOS ROM. No test establishes if the latch by itself is sufficient on the board. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

From guest RAM and flash, test every useful combination of latch value, register bank and direct vs BIOS-mediated write. Read MODE and check rendered RGB palette routing for each test.

## Current implementation choice

Use matching firmware and board and adopt ares MODE protection, retaining the observed BIOS sequence in the executable ROM.

See also [U-1340](U-1340-ngp-kge-mode-privilege.md).
