---
system: snes
component: "Super FX package and Game Pak RAM from the cartridge header"
question: "Which Super FX package and how much Game Pak RAM does a cartridge have when its header does not declare them?"
impact: low
impact_note: "wrong package or RAM size for an image outside the known retail set"
filed_from: "[cartridge content specification](../../crates/top-cart/src/snes/mod.rs) note 10 (issue #5234)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3029 — Super FX package and RAM size from the cartridge header

## Question

The internal header says that a cartridge has a Super FX chip. It has no field
for the package (MARIO CHIP 1, GSU-1, GSU-1A, GSU-2, GSU-2-SP1). The RAM size
has a field only in the extended header, which the earliest cartridge lacks.
What does the board have in those cases?

## Why it matters

The package decides the version byte and the fast multiplier here (U-3020). The
RAM size decides the mirrors of $70–71 and the size of the battery save.

## What the references say

- MAME 0.289 (`snes_slot.cpp`) takes a GSU-2 for a ROM above 1 MiB and a GSU-1
  otherwise, and treats type $13 as the MARIO CHIP 1 (single-source).
- Mesen2 and bsnes do not tell the packages apart.
- With no size declared, Mesen2 gives 64 KiB and bsnes 32 KiB (they differ).
- The board surveys list 32 KiB on the 1C0N board of Star Fox, the one retail
  title without the extended header.

## How it could be settled

Dump the header area of every Super FX cartridge and set it beside the package
marking and the RAM part on the board.

## Current implementation choice

Above 1 MiB: GSU-2. Type $13 with 32 KiB: MARIO CHIP 1. Everything else: GSU-1.
A size of 1–7 in the expansion RAM field counts. Without one, type $13 has
32 KiB and the others 64 KiB (single-source Mesen2). A board profile from a
stronger tier names the exact package.
