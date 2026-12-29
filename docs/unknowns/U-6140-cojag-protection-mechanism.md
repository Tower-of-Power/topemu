---
system: arcade
component: "CoJag hardware security check"
question: "What hardware mechanism do Maximum Force and Area 51 / Maximum Force Duo test in the routines MAME patches at 0x220 and 0x418?"
impact: high
impact_note: "blocks honest launch of maxforce, area51mx, and a51mxr3k"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6140 — Hardware protection mechanism in Maximum Force and Area 51 / Maximum Force Duo

## Question

What physical board, IDE drive, CPLD/GAL, or EEPROM behaviour do the security routines in *Maximum Force* (`maxforce`, `maxf_102`, `maxf_ng`), *Area 51 / Maximum Force Duo* 68EC020 (`area51mx`), and *Area 51 / Maximum Force Duo* R3041 (`a51mxr3k`, `a51mxr3ka`) verify before allowing normal boot?

## Why it matters

TopEmu's clean-room and model-first policies prohibit silent ROM patching. Without knowing and modelling the real hardware check (for example, an ATA `IDENTIFY DEVICE` serial/model field, a specific `VT83C461`/CPLD readback, or an EEPROM/drive signature), these six sets must remain inventory-only.

## What the references say

M1 2400–2441 (`single-source (MAME)`) bypasses the check by overwriting ROM bytes in driver init: `0x03E00008` (`jr $ra`) at ROM offset `0x220` for `maxforce` / `a51mxr3k` and `0x4E754E75` (`rts; rts`) at ROM offset `0x418` for `area51mx`, without documenting what the bypassed routine reads or compares.

## How it could be settled

Inspect the unpatched routines at ROM offset `0x220` (R3041) and `0x418` (68EC020) in an owner-supplied ROM image to document the exact MMIO/ATA/EEPROM transactions they perform, and confirm the expected response on a real board.

## Current implementation choice

No driver yet. Plan keeps `maxforce`, `maxf_102`, `maxf_ng`, `area51mx`, `a51mxr3k`, and `a51mxr3ka` inventory-only until the hardware mechanism is specified and modelled cleanly.
