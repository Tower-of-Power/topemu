---
system: arcade
component: "Atomiswave G1 transfer visibility"
question: "When do PIO and DMA accesses complete, and what happens on cancellation, a short tail or simultaneous boot flash and SRAM access?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5910 — G1 transfer visibility

## Question

When do PIO and DMA accesses complete, and what happens on cancellation, a
short tail or simultaneous boot flash and SRAM access?

## Why it matters

Changing the first visible word or the completion edge changes poll loops and
IRQ order.

## What the references say

G 117–235 copies immediately with a delayed interrupt. F6 118–205 models
progress and cancellation. T1 describes DC protection faults only.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Sweep aligned lengths, a final partial unit, cycle controls and abort positions
on a diagnostic board. Observe strobes, RAM visibility, current counters and
interrupt edges with and without competing reads.

## Current implementation choice

The driver moves 32 bytes at a time at the F6 rate, 27 core clocks per byte.
Each unit is visible in RAM as a whole. A cancelled or failed transfer keeps
the units already moved. None of this is measured.
