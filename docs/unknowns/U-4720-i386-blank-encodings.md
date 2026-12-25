---
system: marty
component: "CPU"
question: "Does the 80386SX agree with the 386EX on the encodings that the manual leaves blank?"
impact: medium
impact_note: "a wrong choice changes an exception into an operation, or the reverse"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4720 — blank encodings of the 80386

**Question** — Does the 80386SX agree with the 386EX on the encodings that the manual leaves blank?

**Why it matters** — A program that uses one, on purpose or in a detection routine, sees an exception where the processor performs an operation, or the reverse.

**What the references say** — The opcode map of the Programmer's Reference Manual leaves `82h`, `D6h`, `F1h`, `0F07h` and many other `0Fh` cells blank, and the group tables leave `/6` of the shifts and `/1` of `F6h`/`F7h` blank. The `SingleStepTests/80386` captures and opcode table, taken on a 386EX, show them as operations: a copy of `80h`, `AL` from carry, exception 1, state load, `/4`, and `TEST`. In the same captures `LOCK BT` raises exception 6, although the manual lists it as valid, and an SIB byte with a scale and no index scales the base, which the SX data sheet calls undefined. All of this is `single-source (SingleStepTests)`, for a later part than the console's.

No source says what a mode field other than 11 does in `MOV` with special registers, or whether an undefined opcode wins over a fetch fault in its later bytes. The SX data sheet (240187-008, table 2.6) ranks a segment or page fault that prevents the fetch of the whole next instruction above a decode fault, which speaks for the fetch fault when the length is known, as with an illegal `LOCK`. It does not say how long an undefined encoding is.

**How it could be settled** — A test program on the console or on another 80386SX, with a published log.

**Current implementation choice** — The behaviour of the 386EX. The mode field is ignored in `MOV` with special registers. An undefined opcode is reported before later bytes are read. The state load of `0F07h` is not implemented: it reports a missing instruction.
