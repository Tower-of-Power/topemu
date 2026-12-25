---
system: marty
component: "Input"
question: "What does the keyboard do with a full queue, which keys repeat, and what does it send after a reset for the keys that are held?"
impact: low
impact_note: "a key held at power-on may not reach the firmware, or a modifier may repeat"
filed_from: "[#3808](https://github.com/Tower-of-Power/topemu/issues/3808)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4758 — Keys of the keyboard: queue, repeat and reset

**Question** — What is lost when the queue is full: a press, a repeat, a release? Do Control, Shift and Alt repeat? Which keys does the keyboard report after a reset, with which flags, and does a key that was repeating go on?

**Why it matters** — The firmware looks for held keys at start. A lost release would leave a key held in the program.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/keyboard.cpp`) refuses a press or a repeat unless the queue still has room for the release of each key held. Control, Shift and Alt do not repeat. A list of at most four keys, set at a reset of the machine, follows every answer to a reset as presses. A reset on the command port ends the repeat, one on the data port does not. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_keyboard.sv`) drops any message that does not fit in 16 bytes, also a release. Every key repeats, and goes on after a reset. The keys held follow only the four-byte answer to the command port, the lowest code first, as plain presses; it marks this as unmeasured.

**How it could be settled** — The keyboard test of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t43_keyboard.c`) fills the queue, releases four keys at once and times the repeat. Holding Shift alone, and holding a key across `A0h`, need a small change to it. We found no published result.

**Current implementation choice** — As in Geartowns, but the keys that follow an answer are all those held at that time, the lowest code first and without the flags, as far as the queue keeps room for their releases. See `crates/top-marty/src/keyboard.rs`.
