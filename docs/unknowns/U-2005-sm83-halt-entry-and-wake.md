---
system: gb
component: "HALT"
question: "At which T-cycle of the HALT fetch is the pending test taken, how many T-cycles later does a DMG-family core sample than a CGB-family core during halted cycles, and..."
impact: medium
impact_note: "Games and test ROMs that halt at the exact cycle an interrupt is raised (frame loops in `halt_bug`,..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2005 — HALT entry sample and wake phase

- System — `gb`
- Impact — medium
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

At which T-cycle of the HALT fetch is the pending test taken, how many T-cycles later does a DMG-family core sample than a CGB-family core during halted cycles, and does the HALT bug exist on CGB?

## Why it matters

Games and test ROMs that halt at the exact cycle an interrupt is raised (frame loops in `halt_bug`, `halt_ime1_timing2-GS`) and emulators that disagree on DMG against CGB behaviour.

## What the references say

SameBoy samples after the opcode fetch completes, 2 T-cycles later on DMG-family halted cycles, and applies the HALT bug on every model (`Core/sm83_cpu.c:1032–1054,1625–1634`). Gambatte restricts the bug to DMG (`libgambatte/src/cpu.cpp:1010–1031`). Mesen2 has a DMG against CGB check split (`GbCpu.cpp:140–166`). Mooneye `halt_ime1_timing2-GS` is claimed to fail on CGB and AGB. A die write-up gives the pending-test table (die-derived).

## How it could be settled

Hardware ROMs that raise IF at each T-cycle around HALT on DMG, MGB, CGB and AGB, with IME 0 and 1; Blargg `halt_bug` on CGB hardware.

## Current implementation choice

SameBoy's samples and the HALT bug on all models (the SM83 spec §7).
