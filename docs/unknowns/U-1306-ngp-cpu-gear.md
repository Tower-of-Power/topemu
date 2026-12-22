---
system: ngp
component: "TLCS-900/H clock gear"
question: "How many SNK ticks make one state and when does a gear write take effect?"
impact: high
impact_note: "affects all cross-device synchronization"
---
# U-1306 — TLCS-900/H clock gear

## Question

How many SNK ticks make one state and when does a gear write take effect?

## Why it matters

An incorrect divisor changes the number of instructions between display events and sound CPU handshakes.

## What the references say

Official SNK tables [7] specify five frequencies. Toshiba [2,6] defines a state relative to the oscillator. ares [8,9] scales input clocks and initializes gear to four. MAME [10] configures 6.144 MHz and charges the instruction table directly.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Count a register-only loop between display edges at gears 0 through 4. Capture the first bus interval following a gear write from RAM and cartridge. Measure cold start separately.

## Current implementation choice

CPU2 (#329). Use §7 input-clock scaling and gear latched per beat (single-source ares for the scale and reset value). Use the ADR-0019 grid and anchor each new rate at the end of the last span charged at the old rate. The board supplies gear changes at the write strobe.
