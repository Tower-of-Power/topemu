---
system: cd32
component: "68EC020 word multiply and divide"
question: "Which operands shorten MULU.W, MULS.W, DIVU.W and DIVS.W below the published maximum times?"
impact: medium
impact_note: "raster timing in loops containing integer products or quotients"
filed_from: "[68EC020 ALU dispatch](../../crates/top-m68020/src/cpu/dispatch/alu.rs) (C-8)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4971 — Operand-dependent clocks for word multiply and divide

- **Question** — With the instruction in cache and both operands in registers, how do the operand bits affect execution time? How soon does division detect quotient overflow or enter the zero-divide exception?
- **Why it matters** — Even with no data bus traffic, a repeated difference of a few clocks can shift a write across a display slot.
- **What the references say** — The Motorola *MC68020 / MC68EC020 Microprocessors User's Manual*, §8.2.8 and the note on p. 8-11, gives maxima for multiply and divide (official). The [CD32 timing specification](../research/cd32/timing.md#3-the-tables) records no operand rule. [U-4908](U-4908-cd32-ec020-timing-on-chip-bus.md) covers the separate question of overlap and board waits.
- **How it could be settled** — Time cache-resident, unrolled sequences on an MC68EC020 with a fixed register source and a fresh dividend or multiplicand for each operation. Compare runs with identical setup and different signs, bit patterns and quotient ranges. For a zero divisor, measure to the first stack access with a bus analyser.
- **Current implementation choice** — C-8 uses the existing ALU sequencer, including each operand transfer, split and wait. Internal steps remain provisional. C-21 is to apply the published maxima until measurements establish a finer rule.
