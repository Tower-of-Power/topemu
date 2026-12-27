---
system: cd32
component: "68EC020 long multiply and divide"
question: "Which operands shorten MULU.L, MULS.L, DIVU.L, DIVS.L, DIVUL.L and DIVSL.L below the published maximum times?"
impact: medium
impact_note: "raster timing in routines using 32-bit or 64-bit integer products or quotients"
filed_from: "[68EC020 ALU dispatch](../../crates/top-m68020/src/cpu/dispatch/alu.rs) (C-9)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4972 — Operand-dependent clocks for long multiply and divide

- **Question** — With the instruction in cache and operands in registers, how do the 32-bit and 64-bit operand bits affect execution time for `MULU.L`, `MULS.L`, `DIVU.L`, `DIVS.L`, `DIVUL.L` and `DIVSL.L`? How soon does long division detect quotient overflow or enter the zero-divide exception, and do 32-bit versus 64-bit or aliased (`Dr == Dq`) forms differ in early termination?
- **Why it matters** — Even with no data bus traffic, a repeated difference of several clocks per long multiply or divide can shift subsequent Chip RAM accesses across display slots.
- **What the references say** — The Motorola *MC68020 / MC68EC020 Microprocessors User's Manual*, §8.2.8 and the note on p. 8-11, gives maximum execution times for long multiply and divide (official). The [CD32 timing specification](../research/cd32/timing.md#3-the-tables) notes that second-word instructions pair with the `#<data>.W` effective-address table rows and records no operand-dependent rule. [U-4908](U-4908-cd32-ec020-timing-on-chip-bus.md) covers overlap and board waits, and [U-4971](U-4971-cd32-ec020-word-muldiv-timing.md) covers the word forms.
- **How it could be settled** — Time cache-resident, unrolled sequences on an MC68EC020 with a fixed register source and fresh 32-bit or 64-bit operands for each form (`MULU.L`, `MULS.L`, `DIVU.L`, `DIVS.L`, `DIVUL.L`, `DIVSL.L`), comparing bit patterns, signs, quotient ranges, overflow and `Dr == Dq` aliasing. For a zero divisor, measure to the first stack write with a bus analyser.
- **Current implementation choice** — C-9 uses the existing ALU sequencer with a two-word prefix, full EA resolution, and 32-bit operand transfer, split and wait handling. Internal step counts remain provisional. C-21 is to apply the published maxima until measurements establish a finer rule.
