---
system: cdi
component: "CDIC disc interface"
question: "How does the CDIC hand sectors to the processor's DMA channel, and when and for how long does it delay its bus acknowledge?"
impact: high
impact_note: "sector transfer path and cycle timing of every access to the chip"
filed_from: "[CDIC disc interface chip](../../crates/top-cdic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4642 — CDIC DMA handshake and processor stall

## Question

How does the CDIC hand sectors to the processor's DMA channel, and when and for how long does it delay its bus acknowledge?

## Why it matters

Data sectors can reach memory through the processor's on-chip DMA; the request and acknowledge sequence decides when the data is valid. The bus-acknowledge delay changes the length of processor accesses to the chip.

## What the references say

cdifan, *cdichips*, `ims66490cdic.md` is the only public description. It was made by studying
the players' disc drivers, says that no datasheet or technical summary is public, and leaves
its register description section unwritten. It names a DMA control register and says the chip can delay its acknowledge to hold the processor briefly, with timing dependencies that are not known (write-up, single source).

MAME, `src/mame/philips/cdicdic.cpp:1180-1202` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) copies
the whole block when DMACTL is written, with the count and direction of
the first DMA channel, and models neither a request line nor a stall. It uses
bits 13–1 for the starting word and advances the memory address alone.

Philips, *SCC68070 Product specification*, April 1993, §8.3–8.5
(official) describes priority, count, abort, bus errors and completion
interrupts on the processor side. It does not specify the CDIC pins.

## Current behaviour

The machine latches a DMACTL write until channel 1 can take the bus.
It walks the chip RAM modulo 16 KiB, one byte or word per acknowledged
operand. Only the memory side decodes registers. A write to DMACTL
replaces the next address, including a write by DMA itself. The current
operand still counts once. Count exhaustion releases the old request.
An active channel's software abort, a bus error or reset cancels it too.
An idle channel can wait for start with a request already present.

These are board choices. The memory side pays its normal waits, with no
extra CDIC stall. Actual pin timing, wrap and reprogramming during a
transfer remain unknown.

## How to resolve

Measure request, acknowledge and bus timing on a real board in both
directions. Try both start orders, abort between two stolen cycles and
restart without another DMACTL write. Check the last word of chip RAM
and the first word reached after it.
