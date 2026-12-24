---
system: marty
component: "CPU"
question: "How many clocks does the 80386SX take to enter an exception or a hardware interrupt through each kind of gate, with the error code and the acknowledge cycles?"
impact: medium
impact_note: "every hardware interrupt pays it"
filed_from: "[top-i386](../../crates/top-i386/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4726 — clocks of exception and interrupt entry

**Question** — How many clocks does the 80386SX take to enter an exception or a hardware interrupt through each kind of gate, with the error code and the acknowledge cycles?

**Why it matters** — Every hardware interrupt pays this time, so it moves the first instruction of each handler.

**What the references say** — The SX data sheet (240187-008) times `INT 3` for each mode (p. 91) and sends the reader to those counts for a port access refused in virtual 8086 mode (p. 86). It gives no count for other exceptions or for hardware interrupts.

**How it could be settled** — A timer on an 80386SX that measures from the interrupt request to a port write at the start of the handler.

**Current implementation choice** — The `INT 3` count of the same mode and gate, plus the acknowledge cycles for a hardware interrupt. An instruction that faults first takes the bus cycles it has done, and so does an entry that faults itself. `BOUND` has its own count, with the reads of its bounds in it. A fault that the new task of a switch raises comes after the whole count of the switch. An error code adds nothing.
