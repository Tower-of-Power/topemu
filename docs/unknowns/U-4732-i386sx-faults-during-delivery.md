---
system: marty
component: "CPU"
question: "On the 80386SX, does a fault set the external bit of its error code when it happens during the delivery of an earlier exception, to which instruction does exception 8 return, and does the opcode F1h check the level of its gate?"
impact: low
impact_note: "visible only to a fault handler that inspects the code or the return address of a broken interrupt table"
filed_from: "[top-i386](../../crates/top-i386/src/cpu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4732 — faults during a delivery

**Question** — On the 80386SX, does a fault set the external bit of its error code when it happens during the delivery of an earlier exception, to which instruction does exception 8 return, and does the opcode F1h check the level of its gate?

**Why it matters** — A debugger or an operating system prints these values when a gate is broken. A program that runs correctly never sees them.

**What the references say** — The 80386 Programmer's Reference Manual (1986) sets the external bit when an event external to the program caused the exception (section 9.7), without naming an earlier exception. It says that the instruction behind exception 8 may not be restarted, and gives no return address (section 9.8.8). Its listing of `INT` checks the level of the gate for `INT n`, `INT 3` and `INTO`, and the manual does not describe `F1h`.

**How it could be settled** — A test program on an 80386SX in protected mode that removes one gate at a time, provokes each kind of event, and prints the error code and the return address. The same program runs `F1h` at level 3 through a gate of level 0.

**Current implementation choice** — The external bit is clear only when a software interrupt fails its own delivery. Exception 8 returns to the point where the first event came in. `F1h` checks the level like `INT n`.
