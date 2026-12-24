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

MAME, `src/mame/philips/cdicdic.cpp:1176-1201` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) copies
the whole block when DMACTL is written, with the count and direction of the processor's DMA
channel 0, and models neither a request line nor a stall.

## Current behaviour

A write to DMACTL returns the chip address to the caller. Every access has the plain bus-cycle length.

## How to resolve

Take a reference emulator's behaviour as the contract; measure the acknowledge delay with a logic analyser on a real board.
