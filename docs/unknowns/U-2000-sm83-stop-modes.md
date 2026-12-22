---
system: gb
component: "Game Boy STOP"
question: "What does STOP do when IME is 1 and a joypad interrupt arrives during wake-up, how long after the second-byte read does the clock stop, and what do the PPU, APU, HDMA..."
impact: medium
impact_note: "Homebrew that uses STOP for a low-power wait and the unused-input corner cases of the CGB speed switch..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2000 — STOP wake-up, IME = 1 and stopped-state side effects

- System — `gb`
- Impact — medium
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

What does STOP do when IME is 1 and a joypad interrupt arrives during wake-up, how long after the second-byte read does the clock stop, and what do the PPU, APU, HDMA and OAM DMA do while the CPU is stopped and on wake-up?

## Why it matters

Homebrew that uses STOP for a low-power wait and the unused-input corner cases of the CGB speed switch depend on it. No licensed game uses STOP outside the speed switch.

## What the references say

SameBoy models the four-way table of W (a selected P1 line low), P (IE & IF & $1F non-zero) and K (KEY1 armed) for IME = 0 and resets DIV on entry (`Core/sm83_cpu.c:357–453`). It marks the timing of the second-byte read as unverified and doubts its own IME-dependent DIV hold. A secondary die write-up agrees with the four-way table for IME = 0 and says that with IME = 1 a joypad interrupt during wake-up dispatches to $0000 with an unreliable stack pointer (`gist c0055300`, die-derived, single-source). ares treats STOP as a one-byte instruction that waits for the joypad interrupt (`ares/component/processor/sm83/instructions.cpp:429–433`). mGBA toggles speed or hands the sleep to the frontend (`src/gb/gb.c:1094–1114`). Pan Docs shows a flow chart and says the PPU output depends on the mode at entry.

## How it could be settled

A hardware test ROM that runs STOP with every (W, P, K, IME) combination and logs DIV, the cycle count to the next instruction and the stack contents; a captured STOP with the LCD in each PPU mode for the display behaviour.

## Current implementation choice

The SM83 spec §8 table for IME = 0. IME = 1 wake-up glitches are not modelled. The PPU, APU, HDMA and DMA side effects are board services with SameBoy as the reference.
