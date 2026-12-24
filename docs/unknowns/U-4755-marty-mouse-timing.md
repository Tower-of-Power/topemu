---
system: marty
component: "Input"
question: "Which pauses restart the report of the mouse, how soon does a part reach the data lines, and what happens to a movement larger than a report?"
impact: low
impact_note: "the pointer jumps or loses movement in a program that reads the mouse slowly or very fast"
filed_from: "[#3805](https://github.com/Tower-of-Power/topemu/issues/3805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4755 — Timing of the mouse

**Question** — After which pause before each edge of the common line does the mouse start a new report? How long after an edge does the part reach the data lines? What does the mouse do with a movement that does not fit in a report of eight bits?

**Why it matters** — A program that reads the mouse slowly, or right after an edge, could see the pointer jump.

**What the references say** — The *FM TOWNS Technical Databook* (3rd ed.) gives a timeout of 150 µs that clears the counters \[research note, section 10]. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/input/input.cpp`, `src/input/input.h`) applies it to the pause before the third edge only and allows 1 ms before the others. Its parts change at the edge. A report has at most 127 counts each way and the rest waits for the next one. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_padport.sv`) applies 150 µs to every pause, changes the first part 20 µs and the others 10 µs after the edge, and stops counting at the limits of eight bits, so the rest is lost. Neither cites a measurement for these.

**How it could be settled** — The mouse test of the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t42_mouse.c`) with a mouse in port 2. It changes each pause in turn, and moves the mouse past the limits. We found no published result.

**Current implementation choice** — As in Geartowns. See `crates/top-marty/src/pad/mouse.rs`.
