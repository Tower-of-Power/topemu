---
system: marty
component: "CPU"
question: "Which exception and error code does the 80386SX raise in the protected transfers for which the manual contradicts itself, and what is the smallest limit it accepts for a 386 task state segment?"
impact: low
impact_note: "visible only to software that inspects the fault of a broken descriptor or task"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4723 — fault codes of protected transfers

**Question** — Which exception and error code does the 80386SX raise in the protected transfers for which the manual contradicts itself, and what is the smallest limit it accepts for a 386 task state segment?

**Why it matters** — It is visible only to a fault handler that inspects the error of a broken descriptor, stack or task.

**What the references say** — The 80386 Programmer's Reference Manual (1986) gives different answers in the instruction pages (17-39 to 17-41, 17-70 to 17-78, 17-142 to 17-144), the task-switch table (7-9) and the exception chapter (9-14 to 9-17): a busy or unavailable task, a stack without room at an inner level, an absent stack segment on a return to an outer level, and bad stack or data selectors inside a task switch. The SX data sheet (240187-008, p. 33) gives a minimum limit above `64h`; the manual needs `67h`.

**How it could be settled** — A test program on an 80386SX that provokes each case and prints the vector and the error code.

**Current implementation choice** — The page of the instruction wins over the general tables, and the minimum limit is `67h`. The table in the header of `top-i386` lists each case.
