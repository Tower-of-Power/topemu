---
system: gb
component: "CGB speed switch"
question: "How long does the CPU pause after STOP with KEY1 armed, in which cycle does the speed bit flip, what are the PPU and APU alignment modes after the switch (including..."
impact: medium
impact_note: "Every CGB game that changes speed pauses; titles that switch with the LCD on or time the pause with DIV or..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2001 — CGB speed-switch pause and transient

- System — `gb`
- Impact — medium
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

How long does the CPU pause after STOP with KEY1 armed, in which cycle does the speed bit flip, what are the PPU and APU alignment modes after the switch (including double to normal speed with the LCD on), and can an interrupt end the pause?

## Why it matters

Every CGB game that changes speed pauses; titles that switch with the LCD on or time the pause with DIV or the timer can drift or lose sync. Audio and video corruption at the switch depend on the alignment.

## What the references say

SameBoy pauses for 0x20008 CPU clock ticks, flips the speed bit after 6 ticks when going to double speed and at once when coming back, freezes the PPU briefly, and notes odd PPU and APU modes as not supported (`Core/sm83_cpu.c:409–452`, `Core/timing.c:472–520`). Pan Docs says 2,050 M-cycles and describes PPU behaviour per mode at entry. Mesen2 stops for 33,942 cycles and calls the number inaccurate but tuned to a test ROM (`Core/Gameboy/GbCpu.cpp:872–877`). ares and mGBA switch instantly. No hardware-backed witness of the pause length was found in the Mooneye or SameSuite trees at the pinned commits. All single-source.

## How it could be settled

A hardware ROM that reads DIV, TIMA and LY before and after the switch from each speed and each PPU mode; a logic-analyser or serial capture of the CPU clock across the switch; compare against SameBoy for the odd alignments.

## Current implementation choice

SameBoy's pause of 131,080 CPU clock ticks and its transient, per the SM83 spec §9. Odd PPU and APU modes are not modelled.
