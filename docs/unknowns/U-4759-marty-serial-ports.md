---
system: marty
component: "System"
question: "What do ports 0A00h to 0A0Bh read on a console?"
impact: low
impact_note: "a program that looks for a serial port could find one or miss one"
filed_from: "[#3809](https://github.com/Tower-of-Power/topemu/issues/3809)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4759 — Ports of the missing serial port

**Question** — What do ports `0A00h` to `0A0Bh` read on a console, and does a write there change anything?

**Why it matters** — The computers have a serial port there, with interrupt 2. A program made for both may look for it.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/system/io.cpp`) reads `FFh` at the six even ports and ignores writes. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_rs232.sv`) says that the console had neither the port nor its modem card. It has both as an option of its own; without it the addresses stay empty. That the console has no serial port is `consensus`. What the ports read is `single-source (Geartowns)`, and we found no measurement.

**How it could be settled** — Read the twelve ports on a console, write `00h` and `FFh` to each and read them again.

**Current implementation choice** — The ports are open: they read `FFh` and ignore writes. Interrupt 2 stays low. See quirk 88 in `crates/top-marty/src/lib.rs`.
