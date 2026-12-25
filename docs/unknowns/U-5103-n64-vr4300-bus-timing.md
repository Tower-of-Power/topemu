---
system: n64
component: VR4300 bus
question: "How many RCP clocks do a single read, a single write and a cache-line refill take on the processor bus of the console?"
impact: medium
impact_note: "the cost of uncached code and of cache misses sets the speed of every game in the Exact profile"
filed_from: "[Nintendo 64 hardware research](../research/n64/hardware.md) (section 8)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5103 — Processor bus and cache-refill timing

## What is known

The processor talks to the companion chip over a 32-bit multiplexed bus. NEC's
manual U10504E gives the processor's own share of the stall of a line fill,
around the memory time: 7 or 8 processor clocks for a data line (table 11-1)
and 13 or 14 for an instruction line (table 11-2). The memory time on this
board has no source yet.

The manual gives the waits between neighbouring instructions as well (section
4.6). It does not say whether the processor compares floating-point registers
by number or by the layout that `Status.FR` selects, nor whether a move from a
coprocessor to a general register counts as a load.

## Current code path

`crates/top-vr4300/src/bus.rs` names each request and its beats, and asks the
machine for the clocks. `crates/top-vr4300/src/interlock.rs` compares
floating-point registers by layout and does not count the moves as loads.

## How to settle

The board-side times come from the optional timing tests of the system test
suite and from the reference emulator. The two interlock questions need a
hardware test that counts clocks.
