---
system: marty
component: "Input"
question: "With a six-button pad, does bit 7 of the pad port read as one, and do low trigger outputs hide buttons A and B?"
impact: low
impact_note: "a program that recognises the pad by bit 7 could take it for a two-button pad"
filed_from: "[#3804](https://github.com/Tower-of-Power/topemu/issues/3804)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4754 — Identification of the six-button pad

**Question** — With a six-button pad, does bit 7 of ports `04D0h` and `04D2h` read as one? Do low trigger outputs of port `04D6h` pull its buttons A and B to zero, as with the pad of the console?

**Why it matters** — A program can use either to tell this pad from another one.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/input.cpp`) sets bit 7 with this pad only, and does not pass its buttons A and B through the trigger outputs. It cites no source. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_padport.sv`) reads bit 7 as zero with every unit and passes the trigger lines of every unit through the outputs. The two agree on the rest: with the common line high the data lines carry Z, Y, X and C.

**How it could be settled** — The pad test of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t41_pad.c`) with a six-button pad in port 1. It shows the port for both levels of the common line and of the trigger outputs.

**Current implementation choice** — As in Geartowns. See `Unit::read` in `crates/top-marty/src/pad.rs`.
