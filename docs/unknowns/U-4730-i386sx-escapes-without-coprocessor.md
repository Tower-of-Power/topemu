---
system: marty
component: "CPU"
question: "What does an untrapped coprocessor escape do on an 80386SX without a coprocessor: does it check its memory operand, and what does FNSTSW AX return?"
impact: low
impact_note: "only software that looks for a coprocessor runs such an escape"
filed_from: "[top-i386](../../crates/top-i386/src/execute/coprocessor.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4730 — coprocessor escapes with no coprocessor

**Question** — What does an untrapped coprocessor escape do on an 80386SX without a coprocessor: does it check its memory operand, and what does `FNSTSW AX` return?

**Why it matters** — Software that looks for a coprocessor runs a few of these instructions with `EM` clear. A wrong answer makes it use one that is not there, or raises an exception that the console does not.

**What the references say** — The SX data sheet (240187-008) says that the inputs from the coprocessor stay inactive when none is present (section 7.1), and that operands move only when the coprocessor asks for them (section 5.1). It names `FINIT`, `FNINIT`, `FSTCW mem`, `FSTSW mem` and `FSTSW AX` as the only instructions for such a test (software must set `EM` before any other escape), and ports `8000F8h` and `8000FCh` for the opcode and the operand (section 5.7). It lists the segment check after the coprocessor checks (table 2.6), without saying whether it happens when no operand moves, how `AX` gets its value, or how the other escapes end.

**How it could be settled** — On the console: `FNSTSW AX` with two different values in `AX` before it, and `FNSTSW` to a word that crosses the segment limit, with `EM` and `TS` clear, and a published log.

**Current implementation choice** — Every escape ends at once. No check and no access for a memory operand. `FNSTSW AX` reads one word from port `8000FCh`.
