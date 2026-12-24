---
system: marty
component: "Input"
question: "Which input bit carries the Zoom button, under which output states, and what does the system software do with it?"
impact: low
impact_note: "the button does nothing"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4715 — The Zoom button of the Marty pad

**Question** — Which input bit carries the Zoom button, under which output states, and what does the system software do with it?

**Why it matters** — The button does nothing.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/input.cpp`) and the FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_padport.sv`) agree: bit 6 of the pad port reads one while the button is held and the common line is one, else zero. With other units the bit returns the common line. Neither cites a measurement. The *FM TOWNS Technical Databook* (3rd ed.) describes the computers' pad, which lacks it.

**How it could be settled** — The pad test of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t41_pad.c`) with a console pad. It names the bit, its level and the state of the common line. We found no published result.

**Current implementation choice** — As in both references. See `Unit::read` in `crates/top-marty/src/pad.rs`. What the system software does with it is not known.
