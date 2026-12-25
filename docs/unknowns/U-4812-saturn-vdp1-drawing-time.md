---
system: saturn
component: "VDP1 timing"
question: "How long does VDP1 take per command and per pixel, and what happens when the list is not finished at the frame change?"
impact: high
impact_note: "frame pacing, draw-end interrupt, manual frame buffer change"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4812 — VDP1 drawing time

- **Question** — What is the cost in system clocks of fetching a command table, of each plotted pixel in each colour mode and calculation mode, of clipped pixels and of skipped tables? When the list is still running at the frame change, is drawing cut, and which status bits show it?
- **Why it matters** — Software waits for the draw-end interrupt or polls the status register before it changes the frame buffer. Wrong timing gives flicker, missing objects or a wrong frame rate.
- **What the references say** — The VDP1 User's Manual states that drawing takes time, gives the status bits and the change modes, and gives no cost figures (unknown).
- **How it could be settled** — Plan ticket R-05 for the reference emulator's cost model; then a console program that times lists of known size against the SCU timers.
- **Current implementation choice** — The crate holds the status registers and the list position; a board-supplied cost table is planned (ticket V1-12). Until then the machine reads a table every 16 clocks, a reading of the reference emulator, and the drawing itself takes no time.
