---
system: jaguar
component: "DMA cadence and Object Processor preemption"
question: "What are the first/last cycle costs, implicit reads and BUSHI grant effects per transfer mode?"
impact: high
---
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

For the initial colour path, reuse an explicit destination read for merge.
With DSTEN clear, issue a separate read for a partial phrase or packed pixel
with an enabled write. Merge the sampled background into the requested
transfer width. An inhibited colour slot takes one internal tick and issues
no write. Local turnaround and outer steps leave the arbiter open to other
requesters.

The Z path dispatches the enabled source and destination depth reads and the
destination depth write through the same arbiter. A suppressed depth write
retires in one internal tick. Phrase bit, data and Z comparisons with
BKGWREN clear use the colour background from an explicit or implicit
destination read. Font reads retain the byte address in both modes. The
arbiter splits an unaligned phrase at physical bus boundaries using the
same rules as other transfers.
