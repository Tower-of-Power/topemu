---
system: gb
component: "CPU bus strobe phase"
question: "At which T-cycle of the M-cycle does a read sample and a write take effect for each register, model and speed, and which accesses see the old value, see the new value..."
impact: high
impact_note: "Mid-scanline register writes (STAT, LCDC, SCX, palettes, WX) and APU register timing produce tearing and..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2007 — Read-sample and write-strobe phase inside the M-cycle

- System — `gb`
- Impact — high
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

At which T-cycle of the M-cycle does a read sample and a write take effect for each register, model and speed, and which accesses see the old value, see the new value or let the CPU value win when the CPU and the PPU or APU touch a register in the same cycle?

## Why it matters

Mid-scanline register writes (STAT, LCDC, SCX, palettes, WX) and APU register timing produce tearing and sound glitches that mealybug-tearoom tests, Mooneye and SameSuite check.

## What the references say

SameBoy keeps a per-register, per-model table of conflict classes in its CPU file with several special cases and hacks (`Core/sm83_cpu.c:31–318`) and its authors mark parts as unverified. Mealybug-tearoom-tests supply DMG and CPU CGB C and D screenshots. Other references use a single phase. Single-source (SameBoy), with hardware screenshots.

## How it could be settled

Hardware captures from mid-line write tests per register and per phase; belongs mainly to R-SYS and R-PPU.

## Current implementation choice

The board places the strobe (the SM83 spec §11); the default is the end of the cycle until R-SYS and R-PPU specify the table.
