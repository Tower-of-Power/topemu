---
system: marty
component: "CPU"
question: "On the 80386SX, does a fault set the external bit of its error code when it happens during the delivery of an earlier exception, to which instruction does exception 8 return, does the opcode F1h check the level of its gate, does an IRET that faults end the block of non-maskable interrupts, and which levels of conforming code can IRET return to?"
impact: low
impact_note: "visible to a handler that inspects a broken interrupt table, and to code that relies on F1h, on nested non-maskable interrupts or on conforming code"
filed_from: "[top-i386](../../crates/top-i386/src/cpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4732 — faults during a delivery

**Question** — On the 80386SX, does a fault set the external bit of its error code when it happens during the delivery of an earlier exception, to which instruction does exception 8 return, does the opcode F1h check the level of its gate, does an IRET that faults end the block of non-maskable interrupts, and which levels of conforming code can IRET return to?

**Why it matters** — A debugger or an operating system prints the code and the address when a gate is broken. The other three decide whether a handler runs at all. No known program depends on them.

**What the references say** — The 80386 Programmer's Reference Manual (1986) sets the external bit when an event external to the program caused the exception (section 9.7), without naming an earlier exception. It says that the instruction behind exception 8 may not be restarted, and gives no return address (section 9.8.8). Its listing of `INT` checks the level of the gate for `INT n`, `INT 3` and `INTO`, and the manual does not describe `F1h`. Section 9.2.1 blocks further non-maskable interrupts until the next `IRET` is executed, without a word on one that faults. For a return to an outer level, the listing of `IRET` wants conforming code with a level number above `CPL`, and that of `RET` one not above the new level.

**How it could be settled** — A test program on an 80386SX in protected mode that removes one gate at a time, provokes each kind of event, and prints the error code and the return address; for exception 8 it breaks the gate of the first exception and that of the second. The same program runs `F1h` at level 3 through a gate of level 0, returns from level 0 to conforming code of level 0 at level 3, and makes the `IRET` of a non-maskable handler fault while a second edge waits.

**Current implementation choice** — The external bit is clear only when a software interrupt fails its own delivery. Exception 8 returns to the point where the first event came in. `F1h` checks the level like `INT n`. An `IRET` that faults ends the block, and `IRET` takes the conforming code that `RET` takes.
