---
system: marty
component: "Bus"
question: "How many clocks does each bus cycle of the processor wait in main memory, video memory, ROM and at the ports?"
impact: medium
impact_note: "decides the speed of all code"
filed_from: "[#4018](https://github.com/Tower-of-Power/topemu/issues/4018)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4761 — Waits of memory and ports

**Question** — How many clocks does each bus cycle of the processor wait in main memory, video memory, ROM and at the ports?

**Why it matters** — Most of the time of a program goes into waits. Loops that wait without a timer run at the wrong speed if they are wrong.

**What the references say** — No document read gives them. The hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc5-pass-fail/c13_bus.c`) have accepted times for 16 loops and for the wait port; they give sums over many cycles, not single waits. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/i386/i386_bus.cpp`, `src/system/machine_profiles.h`) fits its own waits to such loops, on a processor model with other fetches. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) says that its waits are not measured. Geartowns also gives 2 µs to the acknowledge of an interrupt, without a measurement that we found.

**How it could be settled** — A trace of the address strobe and READY on a console. Loops with one kind of cycle at a time, with the row, the distance between cycles and the place in the refresh period under control, would separate the parts.

**Current implementation choice** — The rules in quirks 92 to 95 of `crates/top-marty/src/lib.rs`. With them all 16 loops and the wait port are inside the accepted times. `crates/top-machine-marty/src/machine/speed.rs` checks this with loops of our own.
