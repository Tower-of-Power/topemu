<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2847 — DMA cadence and Object Processor preemption

- System — `jaguar`
- Impact — high
- Source and provisional contract — [Tom blitter specification](../../crates/top-tom/src/blitter.rs), #553

## Question

What are the first/last cycle costs, implicit reads and BUSHI grant effects per transfer mode?

## How it could be settled

Capture request, grant and write signals for each transfer port, alignment and page condition, including disabled DSTEN and BUSHI during an OP header.

## Current implementation choice

Use the documented arbitration and bus service model in notes 11 and 15.
