---
system: arcade
component: "NAOMI G1 arbitration"
question: "At what edges do PIO, cartridge DMA and optional communication DMA acquire and release G1?"
impact: high
impact_note: "Polling loops, DMA completion and link contention"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5843 — NAOMI G1 arbitration

## Question

At what edges do PIO, cartridge DMA and optional communication DMA acquire and
release G1?

## Why it matters

A prematurely visible burst can release a polling loop while the endpoint
still owns G1. Link traffic can expose a tie that a standalone cartridge never
encounters.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[B 30–48] reports mutually exclusive modes. [G 117–166] moves bytes before an
estimated completion. [L 4–16,399–411] leaves G1 service incomplete.

The references do not agree on the address latches of the cartridge:

- [B] has one current address for PIO and DMA, loaded at the first access after
  a write to an offset register. The offset registers do not read back. A DMA
  in the fixed address mode stops the emulator with an error.
- The Flycast revision of the pinned references
  (`core/hw/naomi/naomi_cart.cpp`) has an address for PIO and another for DMA.
  It drops bit 31 of the DMA address and always advances. The offset registers
  read back the address that the transfer reached.

## How it could be settled

Capture chip selects, read strobes and completion against SH-4 timer reads.
Sweep timing register values and interleave a comm request, RAM observer and
PIO poll at every burst boundary. Record first and last visibility and
cancellation.

## Current implementation choice

PIO and DMA have separate address latches, and both read back the address that
they reached. Bit 31 selects the advancing mode for both. Without it a DMA
repeats the word at its address.

Nothing arbitrates between PIO and DMA: a PIO access during a DMA gets its data
at once. A DMA moves one unit of 32 bytes at a time, and each unit is visible
in RAM when it moves. The time of 50 ns per byte is an estimate of the
references.
