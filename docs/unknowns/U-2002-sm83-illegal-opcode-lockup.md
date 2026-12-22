---
system: gb
component: "Illegal opcodes"
question: "What do the address, data and control pins do while the SM83 is locked after an illegal opcode, do IF bits and interrupts keep changing, and is there anything other..."
impact: low
impact_note: "Only crash behaviour of broken ROMs and test ROMs that deliberately execute an illegal opcode depend on it"
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2002 — Illegal opcode lock-up pins and bus

- System — `gb`
- Impact — low
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

What do the address, data and control pins do while the SM83 is locked after an illegal opcode, do IF bits and interrupts keep changing, and is there anything other than reset that recovers it?

## Why it matters

Only crash behaviour of broken ROMs and test ROMs that deliberately execute an illegal opcode depend on it. A debugger needs the state to report.

## What the references say

A die write-up says these bytes decode to no micro-operations, so the CPU never fetches again and even interrupts cannot start (die-derived, single-source). SameBoy and Mesen2 model it as halted with IE cleared (`Core/sm83_cpu.c:346–351`, `Core/Gameboy/GbCpu.cpp:854–863`). mGBA re-executes the opcode with IME cleared (`src/gb/gb.c:1115–1130`). None of the three observes the pins.

## How it could be settled

A logic-analyser capture of the CPU pins after an illegal opcode on DMG and CGB, and a test that raises IF bits while locked and checks the serial and timer registers.

## Current implementation choice

The core locks up after the fetch and proposes no cycles. It does not write IE (the spec §4). The board keeps running.
