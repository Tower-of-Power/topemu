---
system: channelf
component: "F8 3850 CPU"
question: "What do the F8 registers hold at power-on, and what are the unused bits of LR A,IS and LR J,W?"
impact: low
impact_note: "programs initialise what they use; the firmware clears the scratchpad it needs"
filed_from: "[F8 processor specification](../../crates/top-f8/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4064 — Power-on contents and unused register bits

**Question** — What do A, W, ISAR, the scratchpad, the port latches and the memory devices' PC1, DC0 and DC1 hold after power-on? What are bits 7 and 6 of A after `LR A,IS`, and bits 7 to 5 of scratchpad byte 9 after `LR J,W`?

**Why it matters** — A program that reads a register before writing it, or compares the saved status byte as a whole, depends on these values.

**What the references say** — Reset is documented to clear ICB, copy PC0 to PC1 and clear PC0; the *F8 Guide to Programming* (§7.7) says the rest is initialised by the program (official). The same guide's example for `LR A,IS` implies the two upper bits read 0 (official, by example only). Nothing states the upper bits written by `LR J,W`.

**How it could be settled** — A test program that dumps every register before writing it, run from a cold start many times; and a two-instruction test for each transfer.

**Current implementation choice** — Everything is zero at power-on. `LR A,IS` reads the upper bits as 0 and `LR J,W` writes them as 0.
