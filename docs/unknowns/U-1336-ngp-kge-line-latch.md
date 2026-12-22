---
system: ngp
component: "Next-line latches and micro-DMA"
question: "Where are the next-line latches relative to CPU and micro-DMA writes?"
impact: high
impact_note: line placement of raster effects
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1336 · Next-line latches and micro-DMA

**Question.** At what clock do scroll, global sprite offsets, plane order, background control
and NEG/OOWC transfer to the next visible line, and which side wins a simultaneous CPU or
micro-DMA write?

**Why it matters.** A timer-0 micro-DMA stream should move a full scanline horizontally without
introducing a one-line delay or changing only part of a line.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK specifies next-line effects and supplies a TI0 → timer 0 → micro-DMA example with
destination `$8034` (official [1], [2], [6]). Mednafen captures the registers at its emulated H
event ([9], `gfx.cpp:79–120`, `interrupt.cpp:236–248`). ares uses live values for most of these
registers during pixel output ([7], `kge/plane.cpp:1–18`, `kge/dac.cpp:5–19,77–84`).

**Current choice.** Use one set of effective values per drawn line, with writes visible before
the following line's sample. The hardware clock of that sample and same-clock write ordering
remain open.

**Implemented (#333).** `top-k2ge` samples all next-line registers and the 64 sprite records at the
line-start event. A write that commits on the same tick as that event misses the line, because the
board applies the event before the bus commits. A timer-0 micro-DMA stream started by the rising
TI0 edge at a line start therefore reaches the latch one line later (the synthetic raster fixture in
`crates/top-core/src/ngp/tests.rs` pins this).

**Experiment.** Transfer alternating scroll bytes via timer-0 micro-DMA. Vary the write phase
around TI0 and line rollover with a CPU loop while capturing the line offsets and bus write
strobes. Repeat with the other next-line registers.
