---
system: marty
component: "CPU"
question: "On the 80386SX, which accesses count for a data breakpoint, what clears general detect, and what do the undefined settings of the debug and test registers do?"
impact: low
impact_note: "visible to a debugger or a cache test that runs on the console, not to a program that leaves the debug registers alone"
filed_from: "[top-i386](../../crates/top-i386/src/debug.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4736 — edges of the breakpoint and test registers

**Question** — On the 80386SX, which accesses count for a data breakpoint, what clears general detect, and what do the undefined settings of the debug and test registers do?

1. Do the accesses of the processor itself count: descriptor tables, task state segments, page tables, and the frames of interrupts and exceptions?
2. Is an access reported when its instruction then faults? What happens to a hit of the instruction that loads `SS`?
3. Without `LE` and `GE`, when is a data breakpoint reported late or not at all?
4. Does the SX have general detect (`GD`, bit 13 of `DR7`)? Does `RF` mask its fault, and do `INT 1` and the opcode `F1h` clear it?
5. What do the use field 2, the length field 2, and an instruction breakpoint with a length other than one byte match?
6. Which value do the undefined bits of `DR6`, `DR7`, `TR6` and `TR7` return?
7. What does a write to the translation cache store for an attribute whose two bits are equal, and what do `TR6` and `TR7` hold after a lookup without a hit?
8. Do the commands of `TR6` run while paging is on?
9. Is `RF` still set for the first instruction of a handler when it was set in the interrupted program?

**Why it matters** — Only programs that use the debug or test registers can tell. That is a debugger, a protection scheme that keeps data in these registers or traps into its own handler, or a self test at power-up.

**What the references say** — The 80386 Programmer's Reference Manual (1986, chapter 12) describes the breakpoints for "the instruction that accesses the given memory item" and recommends `LE` or `GE`: without them a trap may come one instruction late or never. It says that `RF` makes the processor ignore "any debug fault". It also says that the saved flags of an instruction breakpoint have `RF` set; the manual of the later processors (253668-017, section 15.3.1.1) says the opposite for all of them, and the older text counts here. Its listing of `INT` does not clear `RF`. It leaves `GD` out of its figure of `DR7` and names only the status bit `BD`. The Intel386 DX data sheet (231630-011, section 2.12.3) describes `GD` and says that the bit is cleared "when the exception 1 handler is invoked", in the context of a fault that `GD` caused. The Intel386 SX data sheet (240187-008) has no such section. For the test registers the manual (section 10.6) calls equal attribute bits undefined; the DX data sheet (section 2.11.2) says that 00b never matches and 11b always does in a lookup, and also leaves the value after a write undefined. Both call the other fields undefined after a miss. The manual recommends paging off for these commands; the DX data sheet says that it must be off to enable the test hardware.

**How it could be settled** — A test program on an 80386SX that sets one breakpoint at a time on a descriptor, a stack slot and an operand of an instruction that faults, and prints `DR6` and the return address from its handler; and one that writes all ones to each register and reads it back.

**Current implementation choice** — Operands of instructions count, with the stack slots of calls and of software interrupts. System tables and the frames of exceptions and external interrupts do not, so a breakpoint on the stack of the debug handler cannot repeat for ever. A fault drops the hits of its instruction, which will run again. A hit of an instruction that loads `SS` waits for one more instruction. Every report is exact. The SX has `GD` as the DX does; `RF` masks its fault, and a debug exception clears it but neither `INT 1` nor `F1h` does. Use 2 matches nothing. The length field masks address bits as it is, also for the value 2 and for instructions. Undefined bits stay zero. A write to the cache takes the first bit of each pair, and a miss changes only the hit bit. The commands run with paging on too. `RF` stays set on entry to a handler, except that of a software interrupt. A shutdown loses a trap that waits.
