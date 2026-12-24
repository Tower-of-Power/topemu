---
system: marty
component: "DMA"
question: "How long is the processor off the bus during a DMA unit, and what does it get between two units?"
impact: low
impact_note: "moves cycles of the processor by a few clocks while a sector or a track is sent"
filed_from: "[#4018](https://github.com/Tower-of-Power/topemu/issues/4018)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4762 — Share of the bus during DMA

**Question** — How long is the processor off the bus during a DMA unit, and what does it get between two units?

**Why it matters** — A program that works during a disc read runs slower. How much slower depends on this.

**What the references say** — The hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc5-pass-fail/c39_transfer.c`) accept 3900 to 4000 µs for 2048 bytes with an idle processor, and 3850 to 4050 µs with one that writes to main or video memory. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/system/upd71071.h`, `src/system/upd71071.cpp`) uses 1917 ns for a unit and leaves the processor the last sixth of it in single mode. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) clocks the controller at half the clock of the processor and gives no source for it. The time from a request to the first unit is in none of them.

**How it could be settled** — On a console, count the passes of a loop during a transfer in single and in demand mode, with loops in main memory and in ROM, and compare with the same time without a transfer.

**Current implementation choice** — Quirk 96 in `crates/top-marty/src/lib.rs`: 25 clocks for a single unit, then one cycle for a processor that waits. In demand and block mode the controller keeps the bus until the request ends. A unit starts when it is due and the cycle in progress has ended, without another delay. A request that never ends in cascade mode, or in demand mode with automatic start, stops the processor for good.
