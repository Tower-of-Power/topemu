---
system: marty
component: "CPU"
question: "How many clocks do real-mode near and far returns and a loop instruction that falls through take on the 80386SX, and when does its prefetch queue refill?"
impact: medium
impact_note: "returns and loops are common, and the queue decides how code timing depends on wait states"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4727 — clock counts the data sheet leaves out

**Question** — How many clocks do real-mode near and far returns and a loop instruction that falls through take on the 80386SX, and when does its prefetch queue refill?

**Why it matters** — Returns and loops are common instructions, and the queue decides how the speed of code depends on the wait states of its memory.

**What the references say** — The clock table of the SX data sheet (240187-008, pp. 81-94) has no usable real-mode count for these returns, and neither it nor the Programmer's Reference Manual (p. 17-104) separates a loop that falls through. The data sheet estimates that fetching adds about 5% to the total of a program (p. 80).

**How it could be settled** — Timed loops on an 80386SX, with the code in memory of known wait states.

**Current implementation choice** — A near return takes `12+m` clocks, the protected count of the SX, and a far return in real mode `18+m`, the count of the 80386. A loop that falls through takes `11+m`, as a taken one. The 5% is not applied. The other blank cells and rules:

- `STD` takes 2 clocks, as on the 80386. `SALC` takes 2, as `LAHF`.
- A coprocessor instruction takes 2 clocks, one bus cycle. The board has no coprocessor to answer it (U-4730).
- A task switch without a count takes that of a direct `CALL` between the same kinds of task. A program in virtual 8086 mode counts as a 386 task there.
- A repeated `INS` or `OUTS` in virtual 8086 mode takes the count for an access that the port bitmap decides. With a count of zero, no mode asks the bitmap, and the instruction takes the count without it.
- A bit scan of zero counts every bit of its operand.
- The bus cycles of an instruction come first and the rest of its count behind them. Where the printed count is shorter than the bus cycles, as for `PUSHA` with doublewords, the bus cycles count.
- Page table accesses and wait states come on top of the count.
