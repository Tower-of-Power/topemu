---
system: arcade
component: "Cubo CD32 BIOS and Extended ROM"
question: "Do all Cubo CD32 boards use stock retail CD32 Kickstart 3.1 r40.60 and Extended ROM r40.60, or were modified ROMs fitted?"
impact: high
impact_note: "determines required bios_sets hashes and boot behaviour"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6271 — Cubo CD32 BIOS and Extended ROM

## Question

Do all Cubo CD32 hardware revisions use unmodified retail Commodore CD32
Kickstart 3.1 r40.60 and Extended ROM r40.60 images, or did C.D. Express fit a
patched ROM or external boot/expansion ROM on any revision?

## Why it matters

`top-arcade` identifies firmware strictly by exact byte length, CRC32, and
SHA-1. Any modified ROM or expansion boot ROM changes the `bios_sets` recipe,
memory map (`$F00000..$F7FFFF`), and cold-boot sequence.

## What the references say

- **C1, C2, C3** (`consensus`): Cubo CD32 physically reuses a stock retail
  Amiga CD32 console on a baseplate.
- **C9, C10** (`single-source`): Emulation documentation states that Cubo sets
  require the standard CD32 Kickstart and Extended ROM r40.60. Neither source
  was verified against a file hash in this study, and no check was made for
  expansion diagnostic ROMs at `$F00000..$F7FFFF`.

See the [reference list](../research/cubo-cd32/README.md#7-references) and
retail CD32 firmware notes in [cd32/README.md](../research/cd32/README.md#firmware).

## How it could be settled

Verify the BIOS set hashes in pinned MAME `cubo.cpp` and WinUAE's Cubo CD32
preset against owner-supplied hardware dumps, and inspect the expansion board
for any EPROM or flash socket mapped into `$F00000..$F7FFFF`.

## Current implementation choice

No driver yet. Plan assumes stock retail CD32 r40.60 Kickstart and Extended
ROM hashes (`U-4920` trademark boot flow) pending verification.
