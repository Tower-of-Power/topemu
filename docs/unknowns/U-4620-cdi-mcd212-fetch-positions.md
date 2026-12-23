---
system: cdi
component: "MCD212 raster positions"
question: "At which clock of the line does the MCD212 fetch the DCA, raise `DA`, change `PA` and set the interrupt flag, and where does the interlace half line fall?"
impact: medium
impact_note: "mid-line register changes, status polling loops and interrupt latency"
filed_from: "[MCD212 timing](../../crates/top-mcd212/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4620 — Position of the DCA fetch, the status edges and the interrupt

## Question

At which clock of the line does the MCD212 fetch the DCA, raise `DA`, change `PA` and set the
interrupt flag, and where does the interlace half line fall?

## Why it matters

Software that polls `DA`, waits for the line interrupt or rewrites the control program close to
retrace sees these positions. A line renderer that applies the DCA at the wrong boundary shows
register changes one line early or late.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §5.2–5.4 gives the
DCA as executed "during horizontal retrace" and the ICA "during vertical retrace", `DA` as high
during the active part of the field and `PA` as the field parity (official). It gives no clock
numbers for these events. No hardware measurement was found.

## Current behaviour

The DCA of a line is applied before the line's first pixel; `DA` and `PA` are inputs supplied by
the raster owner (`Mcd212::set_raster_status`). The half line of an interlaced field is carried
as a half-line count (`Raster::half_lines_per_field`) without a position.

## How to resolve

A test program on a real player that reads the status byte in a tight loop timed by the
processor's timer, and one that changes a colour entry from the DCA at each slot; or the
reference emulator's documented behaviour.
