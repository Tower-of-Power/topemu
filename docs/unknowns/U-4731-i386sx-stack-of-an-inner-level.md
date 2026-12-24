---
system: marty
component: "CPU"
question: "When a far transfer on the 80386SX changes the level, what happens to the upper half of ESP if the new stack segment is a 16-bit one, which exception does a task state segment raise that is too short to hold the new stack, and may a frame wrap at 64 KiB?"
impact: low
impact_note: "visible only to a 16-bit stack whose program reads ESP, and to the fault handler of a broken task"
filed_from: "[top-i386](../../crates/top-i386/src/execute/far.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4731 — stack of an inner level

**Question** — When a far transfer on the 80386SX changes the level, what happens to the upper half of ESP if the new stack segment is a 16-bit one, which exception does a task state segment raise that is too short to hold the new stack, and may a frame wrap at 64 KiB?

**Why it matters** — Code that addresses its stack through `ESP` after a change of level needs the upper half to be right. The exception matters only to a handler that inspects the fault of a broken task state segment.

**What the references say** — The 80386 Programmer's Reference Manual (1986) loads `SS:ESP` or `SS:SP` from the task state segment by the format of the gate or of the segment, and does not say what the upper half holds afterwards (`CALL`, `RET`, section 6.3.4.1). Section 6.3.4.2 says that a return restores `ESP`. On later processors of the family a return to a 16-bit stack is known to keep the upper half of the inner level. The listings want the whole frame inside the limit and do not mention a wrap. Its listing of `CALL` does not check the limit of the task state segment; table 9-5 gives exception 10 with the selector of the segment for a limit under 103, but only during a task switch.

**How it could be settled** — A test program on an 80386SX that calls an inner level with a 16-bit stack and a known upper half of `ESP`, reads `ESP` there and after the return, returns through a frame that wraps, and repeats the call with a task state segment that ends before the new stack.

**Current implementation choice** — The B bit of the new stack segment selects `SP` or `ESP`, and `SP` leaves the upper half as it was. Each slot is checked alone, so a frame may wrap at 64 KiB. A short task state segment raises exception 10 with its own selector.
