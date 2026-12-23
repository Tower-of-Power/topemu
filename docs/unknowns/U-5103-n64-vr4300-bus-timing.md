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

The processor talks to the companion chip over a 32-bit multiplexed bus, so 64-bit data and cache lines take several beats. The research session did not read a source that gives the beat timing on this board.

## Current code path

No bus interface exists yet (plan ticket CPU-22).

## How to settle

Ticket R-SPEC-CPU reads the manual's bus chapter for the protocol; the board-side wait times come from the optional timing tests of the system test suite and from the reference emulator.
