---
system: ngp
component: "Raster readback and counter reload"
question: "What is the H counter reload phase and are paired raster reads coherent?"
impact: medium
impact_note: polling and rollover
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1339 · Raster readback and counter reload

**Question.** What are the horizontal counter's exact reload value, first decrement and
relationship to each HBlank edge? Can word reads at `$8008` observe bytes from different lines?

**Why it matters.** Polling effects need a counter that continues through HBlank and VBlank.
Read coherency affects rollover detection.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK describes bits 9:2 of a 10-bit down counter through drawing and blanking (official [1],
[2]). Mednafen uses the remaining line time divided by four ([9], `gfx.cpp:352–354`,
`interrupt.h:24`). MAME counts elapsed time and ares increments an elapsed count only during
pixel output ([8], `k1ge.cpp:45–61`, [7], `kge/kge.cpp:40–60`, `kge/memory.cpp:24–25`).

**Current choice.** Use the official direction, vertical line readback and continuous count. Use
515 minus elapsed clocks as a working reload convention. The exact sample phase and byte pairing
need a measurement.

**Implemented (#333).** `$8008` reads `(515 − elapsed clocks) >> 2`, clamped at clock 514. A pixel
column is output every three clocks from the line start, so immediate state (LUTs, palette words,
maps, patterns, MODE) splits a line at the written column.

**Experiment.** Capture time-stamped byte reads of both registers across line end and VBlank.
Compare with aligned word reads and identify which byte changes first.
