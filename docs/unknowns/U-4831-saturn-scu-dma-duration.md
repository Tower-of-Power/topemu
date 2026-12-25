---
system: saturn
component: "SCU DMA"
question: "How long does an SCU DMA transfer take on each bus pair, and when are the SH-2 processors stopped by it?"
impact: high
impact_note: "frame rate of programs that move data every frame"
filed_from: "[SCU](../../crates/top-scu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4831 — Duration of an SCU DMA and its effect on the processors

- **Question** — How many clocks does each long word take between the CPU bus and the B-bus, the CPU bus and the A-bus, and the A-bus and the B-bus? How long is the start-up, and which accesses of the processors proceed meanwhile?
- **Why it matters** — Programs send several hundred kilobytes a frame with these transfers and wait for the end interrupt.
- **What the references say** — The SCU manual gives the peak clock rates of the buses and rules for use, not the time of a transfer (official for the rates, unknown for the rest).
- **How it could be settled** — The reference emulator first (plan ticket R-04); then a console program that times transfers of several sizes while the slave runs a counting loop.
- **Current implementation choice** — The chip moves one unit per step. The board gives it the longer of the times of its two sides (`top_saturn::bus::dma_cost`), where the work RAM counts as nothing, and at least one clock. There is no start-up time. A unit that touches the CPU bus holds it, so the processors wait for as long as a transfer lasts. A unit between the A-bus and the B-bus holds only those two. A long word of a DSP transfer takes two clocks on the CPU bus and does not hold it. The costs are readings of the reference emulator.
