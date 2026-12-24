---
system: marty
component: "CPU"
question: "What do SGDT, SIDT, SLDT, STR, SMSW and LAR leave in the bits that the manuals leave open, and can the 80386SX change the ET bit of CR0? Do VERR, VERW, LAR and LSL set the accessed bit?"
impact: low
impact_note: "visible only to software that prints or tests the raw values, such as a processor detection routine"
filed_from: "[top-i386](../../crates/top-i386/src/execute/system.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4729 — open bits of the system register instructions

**Question** — On the 80386SX:

1. What do `SGDT` and `SIDT` store in the top byte of the base with 16-bit operands?
2. What do `SLDT`, `STR` and `SMSW` leave in the upper half of a 32-bit register?
3. What does `LAR` give in bits 16 to 19?
4. Can a write to `CR0` clear `ET`?
5. Do `VERR`, `VERW`, `LAR` and `LSL` set the accessed bit of the segment, and does `LAR` then show it?

**Why it matters** — Processor detection routines read some of the first four. The last matters to an operating system that watches the accessed bit, or that keeps its table in read-only memory.

**What the references say** — The Programmer's Reference Manual contradicts itself on the first: the page of `LGDT` says that the store always writes all 32 bits of the base, the page of `SGDT` says that a 16-bit store writes zero in the top byte. It describes the second as a store of a word. The self-checking image `barotto/test386.asm` (revision `cfd052d`), which was written for emulators, expects `SMSW` with a 32-bit register to give all of `CR0`. The manual calls the third undefined. The SX data sheet (240187-008, table 2.2) does not list `ET` among the bits of `CR0`. Section 5.1.1 of the manual says that a selector test instruction sets the accessed bit; the pages of the four instructions do not mention it.

**How it could be settled** — A test program on an 80386SX that loads a table base with a nonzero top byte, runs each instruction on a register full of ones, writes `CR0` with `ET` clear, and reads the descriptor again after each selector test.

**Current implementation choice** — The store writes all 32 bits. `SMSW` with a 32-bit register writes all of `CR0`; for `SLDT` and `STR` the upper half of the register stays. `LAR` gives zero in bits 16 to 19. `ET` can be written. A selector test that succeeds sets the accessed bit, and `LAR` gives the bit as it was before.
