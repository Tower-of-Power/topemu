---
system: marty
component: "CPU"
question: "On the 80386SX, what does a task switch do when the old task state segment is not usable, when a page of either segment is absent, when the new segment has the 16-bit format, and when the new task faults before its first instruction?"
impact: low
impact_note: "visible to an operating system that switches tasks in hardware with broken or paged-out task state segments, or that mixes the two formats"
filed_from: "[top-i386](../../crates/top-i386/src/execute/task.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4735 — edges of a task switch

**Question** — On the 80386SX, what does a task switch do when the old task state segment is not usable, when a page of either segment is absent, when the new segment has the 16-bit format, and when the new task faults before its first instruction?

1. Which exception and error code report an old task state segment that is not loaded or too short?
2. Which writes are done when a page of one of the two segments is absent, and to which task does the page fault belong?
3. With a 16-bit segment, what do the upper halves of the general registers, `FS` and `GS` hold afterwards? With a 32-bit one, what is written in the upper half of a selector slot?
4. Does a trap that waits (the T bit of the segment, or a single step of the old task) survive a fault in the new task before its first instruction?
5. Does such a fault count as a second one, for exception 8, when the switch itself delivered an exception?
6. At which level does the new task run its handler when its `CS` was refused?
7. Does `JMP` clear `NT` in the new task, or does the bit come from its segment?

**Why it matters** — The handler of such a fault sees the saved registers, the error code and the level. No known program depends on them: a console program that switches tasks at all keeps its segments present and in the 32-bit format.

**What the references say** — The 80386 Programmer's Reference Manual (1986, section 7.5) lists the steps of a switch and says that a fault after the state was loaded belongs to the new task. It checks the limit of the new segment and says nothing about the old one. The Intel386 SX data sheet (240187-008, table 2.7) warns that an instruction cannot be restarted when it switches to a task state segment that is only partly present, so the real processor does not check all pages first. For the 16-bit format the manual of the later processors (Intel, *IA-32 Software Developer's Manual*, volume 3, 253668-017, section 6.6) says that the upper halves of the general registers "are modified and not maintained", without a value. The self-checking image `barotto/test386.asm` (revision `cfd052d`, stage 22h), which was written for emulators, expects `FFFFh` there. On the seventh point table 7-2 of the 1986 manual says "Cleared", while table 6-2 of the later one takes the value from the new segment, and the image expects that too. None of them describes the other points.

**How it could be settled** — A test program on an 80386SX in protected mode that switches between two tasks with one thing broken at a time, and prints both segments, the registers and the error code from a handler that is a task of its own.

**Current implementation choice** — All checks of both segments, with the pages of every field that the switch uses, come before the first write, and a fault there belongs to the old task. An old segment that is not usable raises exception 10 with its own selector. A 16-bit segment sets the upper halves of the general registers to `FFFFh`, and clears those of `EIP` and the flags, and makes `FS` and `GS` null. A selector is saved in a 32-bit slot with an upper half of 0. A fault in the new task before its first instruction loses the T bit trap, and counts as a second fault if the switch delivered an exception. A single step of the old task traps in the new one. The level is the `RPL` of the new `CS` even when that selector is refused. `JMP` takes `NT` from the new segment.
