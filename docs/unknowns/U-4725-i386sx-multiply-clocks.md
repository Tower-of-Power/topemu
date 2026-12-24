---
system: marty
component: "CPU"
question: "How many clocks does an 80386SX multiply take when the multiplier is an exact power of two, and do the printed clock ranges of a doubleword memory operand already include the second bus cycle?"
impact: low
impact_note: "a few clocks for each multiply"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4725 — multiply clocks at the edges

**Question** — How many clocks does an 80386SX multiply take when the multiplier is an exact power of two, and do the printed clock ranges of a doubleword memory operand already include the second bus cycle?

**Why it matters** — It changes the length of a multiply by one to three clocks.

**What the references say** — The manual (pp. 17-63 and 17-116) gives the ceiling of the base-2 logarithm of the multiplier, at least 3, plus a constant. The SX data sheet (240187-008, p. 94) prints the logarithm in plain square brackets. Its doubleword memory ranges (p. 83) are two clocks above what the constant gives.

**How it could be settled** — Timed loops on an 80386SX with a fixed multiplier, with an operand in a register, at an even address and at an odd address.

**Current implementation choice** — The ceiling, with 3 for zero, as the data sheet has it, and for one, as its formula gives. A doubleword operand at an even address adds nothing to the range, and one at an odd address adds two clocks.
