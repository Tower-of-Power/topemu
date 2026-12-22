---
system: gb
component: "CPU reset"
question: "What is the CPU instruction register, `PC`, IME and EI-pending state in the first M-cycles after reset or power-on on each model, and does a reset during HALT or STOP..."
impact: low
impact_note: "Boot ROM hand-off (R-BOOT) and games that reset the console from software need a defined starting state"
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2009 — CPU state after reset and power-on

- System — `gb`
- Impact — low
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

What is the CPU instruction register, `PC`, IME and EI-pending state in the first M-cycles after reset or power-on on each model, and does a reset during HALT or STOP differ from power-on?

## Why it matters

Boot ROM hand-off (R-BOOT) and games that reset the console from software need a defined starting state.

## What the references say

A die write-up says the instruction register holds a NOP at start so the first cycle fetches `PC` (die-derived, single-source). No other reference documents the first cycles, and no test ROM covers them.

## How it could be settled

Hardware measurement of the first bus cycles after reset on DMG, MGB, CGB and AGB; Mooneye `boot_regs-*` and `boot_hwio-*` cover the hand-off values (R-BOOT).

## Current implementation choice

IME 0, no armed EI, not halted or stopped, IR = NOP (the SM83 spec §12).
