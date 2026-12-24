---
system: channelf
component: "F8 3851 program storage unit"
question: "What do a timer load right after a time-out, a read of the two write-only ports and power-on leave in a 3851 or 3853?"
impact: low
impact_note: "the console wires no 3851 interrupt pin; matters to cartridges and homebrew that use a timer"
filed_from: "[3851 specification](../../crates/top-f8/src/psu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4065 — 3851 timer and interrupt details

**Question** — Three points of the 3851 (and of the 3853, which shares the logic): (1) whether a write to the timer port also drops a time-out that has reached the synchronising flip-flop but not yet the timer interrupt flip-flop; (2) what a read (ROMC 1B) of the interrupt control port or the timer port puts on the data bus; (3) the contents of the timer, the control port, the flip-flops and the port outputs after power-on.

**Why it matters** — They decide rare paths that a test program or a protection could exercise.

**What the references say** — The *F8 User's Guide* §3.6.1 says that loading the timer clears the timer interrupt flip-flop and does not mention the synchronising one; §3.6 says the two ports cannot be read back and gives no value; §3.1.10 says ports, timer and control are not initialised at power-on (official, incomplete). The *F8 Guide to Programming* (§7.7) asks the program to load the interrupt logic before use.

Two earlier parts of this question are settled by the *F8 User's Guide*: Fig. 3-8 prints that a load presets the divider so that the first shift comes two clock periods later, and Fig. 3-10 shows the control port selecting both the source that is served and bit 7 of the vector.

**How it could be settled** — A program that loads the timer in each of the cycles around a time-out and sees whether an interrupt arrives; reads of the two ports with a known byte left on the bus.

**Current implementation choice** — A load drops a time-out in either flip-flop. The write-only ports do not drive the bus on a read. At power-on the flip-flops are clear, the control port is 0, the port latches are 0 and the timer is in its stopped state.
