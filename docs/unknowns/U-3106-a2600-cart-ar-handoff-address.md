---
system: a2600
component: cartridge
question: "What physical address and write-count state does the Supercharger board hold at the first fetch of $00FA after a real load?"
impact: low
impact_note: "The history enters the state hash but cannot change what a program reads."
filed_from: "the fast-load implementation (issue #1098) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3106 — Cartridge address history at the loader handoff

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

What physical address did the 6507 put on the bus in the cycle before it fetched the opcode at $00FA after a real load, and what other cartridge latch state (address history, write-count phase) does the board hold at that instant?

## Why it matters

The Supercharger counts changes of the physical address after a latching read, and keeps the previous cycle's address between cycles. A fast load has to leave a value there. With no write pending the value cannot change what a program reads, because the first cycle after the handoff compares against it and a latching read restarts the count. It does enter the state hash, so a fast load and a real load differ there unless the same value is chosen.

## What the references say

Note 20 places the loader's final `JMP $00FA` at BIOS `$FA1A` (\[7] `bios.go:148`, \[19]; medium, a static reading), which makes the last address of the real run the high operand byte of that jump, `$FA1C`, physical `$1A1C`. The note, which this entry follows, cites no reference for the address history, and none is known to specify it.

## How it could be settled

The differential test of note 20 can read the latch at the first fetch of $00FA after a real load (media-gated). It needs a debugger accessor for the address history, which the cartridge does not expose today.

## Current implementation choice

Issue #1098 sets the history to `$1A1C` (`HANDOFF_ADDRESS` in `top_a2600::cart::fastload`), with the write count and armed flag cleared. The differential test does not compare it, and does not compare the held byte either: the cartridge exposes neither latch to the console, so both need a debugger accessor before the test can check them. The held byte is covered by the board tests and by the stub's control commit in the console tests.
