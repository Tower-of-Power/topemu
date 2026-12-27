---
system: cdi
component: "CDIC disc interface"
question: "What raises the CDIC interrupt, at which processor level, how is it cleared, and how is the interrupt vector register used?"
impact: high
impact_note: "the disc driver waits on this interrupt for every sector"
filed_from: "[CDIC disc interface chip](../../crates/top-cdic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4641 — CDIC interrupt causes, level and vector

## Question

What raises the CDIC interrupt, at which processor level, how is it cleared, and how is the interrupt vector register used?

## Why it matters

The system software is driven by the chip's interrupt for sector arrival and audio buffer turnover. A wrong cause or a missing acknowledge stops the boot or breaks audio.

## What the references say

cdifan, *cdichips*, `ims66490cdic.md` is the only public description. It was made by studying
the players' disc drivers, says that no datasheet or technical summary is public, and leaves
its register description section unwritten. It names an interrupt vector register and says nothing about causes, level or acknowledge (write-up, single source). The board wiring is U-4605.

MAME, `src/mame/philips/cdicdic.cpp:530-568`, `:1045-1047`, `:1087-1122`,
`:1170-1178`, `:1235-1256`, `:1449`, `:1491-1494` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source): the
output is active while bit 15 of ABUF or XBUF is set. A stored sector sets XBUF, a new audio-map
buffer sets ABUF, and reading a register clears its bit. The acknowledge cycle returns the low
byte of IVEC. An ordinary read of IVEC falls through to zero. A write to
ABUF or XBUF changes the stored word without explicitly resampling the
line. The board connects the output to `IN4` (U-4605).

## Current behaviour

`top_cdic::Cdic` keeps the causes independent, including when a map
turns over on the same tick as a sector arrives. Acknowledge and ordinary
IVEC reads leave both pending. Either byte lane of a buffer register
services its flag. The line follows the flags even on software writes
(choice). The DMA completion interrupt belongs to the processor and
survives servicing both flags.

## How to resolve

Confirm the level from a service-manual schematic. Trace IN4 across
flag writes, low-byte reads, IVEC reads and interrupt acknowledge with
both causes pending on a real player.
