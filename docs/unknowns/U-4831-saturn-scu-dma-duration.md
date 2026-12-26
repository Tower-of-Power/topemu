---
system: saturn
component: "SCU DMA"
question: "What are the Saturn SCU DMA start, transfer and completion times on each bus pair, and when do the SH-2s stall?"
impact: high
impact_note: "frame rate of programs that move data every frame"
filed_from: "[SCU](../../crates/top-scu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4831 — Duration of an SCU DMA and its effect on the processors

- **Question** — How long from trigger to grant, per long word and from the last write to release and interrupt? What progress can cache-only loops make during CPU-bus DMA? How do refresh, VDP2 bank use and competing writes alter the times?
- **Why it matters** — Programs send several hundred kilobytes a frame with these transfers and wait for the end interrupt.
- **What the references say** — [R-04, SCU DMA duration and overlap](../research/saturn/bus-costs.md#scu-dma-duration-and-overlap) gives per-pair estimates. Sega allows work RAM access during A-to-B DMA. CPU writes can delay its start and software must avoid both buses during transfer (ST-097-R5 p. 2, ST-210 p. 5, official). Mednafen overlaps the two sides, adds occasional SDRAM and VDP2 waits and requests a halt for CPU-bus transfers (single-source). Ymir can stall both processors for any active DMA and delays some interrupts separately.
- **How it could be settled** — Measure legal direct transfers on each bus pair across 31-word boundaries and blanking. Compare the slave counting from cache with a work RAM loop. Capture grant, strobes, release and end interrupt independently.
- **Current implementation choice** — R-04 T3 charges the longer side per step, at least one clock, with no fixed start delay or variable SDRAM and VDP2 penalties. CPU-bus transfers reserve that bus. A-to-B transfers reserve the A/B path. The final step raises end before the board charges its duration. DSP transfers use a separate two-clock minimum.
