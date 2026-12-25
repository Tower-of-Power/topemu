---
system: cdi
component: "MCD212 raster positions"
question: "At which clock of the line does the MCD212 fetch the DCA, raise `DA`, change `PA` and set the interrupt flag, and when does a change of raster format act?"
impact: medium
impact_note: "mid-line register changes, status polling loops and interrupt latency"
filed_from: "[MCD212 raster](../../crates/top-mcd212/src/beam.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4620 — Position of the DCA fetch, the status edges and the interrupt

## Question

At which clock of the line does the MCD212 fetch the DCA, raise `DA`, change `PA` and set the
interrupt flag, and when does a change of raster format act?

## Why it matters

Software that polls `DA`, waits for the line interrupt or rewrites the control program close to
retrace sees these positions. A line renderer that applies the DCA at the wrong boundary shows
register changes one line early or late.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §5.2–5.4 gives the
DCA as executed "during horizontal retrace" and the ICA "during vertical retrace", `DA` as high
during the active part of the field and `PA` as the field parity (official). It gives no clock
numbers for these events. Its figure 4-2 gives their order in a line, in periods of 32 clocks:
refresh, display fetches, refresh, DCA, free run. Its tables 5-6 and 5-7 settle where the interlace half line falls: after
the active lines of the odd field and before those of the even field.

The Green Book, V.4.5.1, says that a row of the line table runs between the end of the previous
line and the start of the line it belongs to (official), so row 0 acts on the first active line.
MAME at commit `6d6de13e5f38`, `src/mame/philips/mcd212.cpp:1026`, runs row 0 near the end of the
first active line, so there it acts on the second one. No hardware measurement was found.

## Current behaviour

`Mcd212::advance` treats a line as one step. The DCA row of a line, and any interrupt it raises,
act at the start of that line, before its horizontal retrace. `DA` and `PA` change at the start of
a line; `PA` changes at the end of the active area, not at the vertical sync. A write that changes
the raster format acts on the running counters at once.

## How to resolve

A test program on a real player that reads the status byte in a tight loop timed by the
processor's timer, and one that changes a colour entry from the DCA at each slot; or the
reference emulator's documented behaviour.
