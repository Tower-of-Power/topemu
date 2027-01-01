---
system: arcade
component: "Psikyo bus widths and waits"
question: "What are the mode straps, physical port widths, WAIT inputs, refresh stalls and arbitration rules on each revision?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6501 — Psikyo bus widths and waits

## Question

What are the mode straps, physical port widths, WAIT inputs, refresh stalls and
arbitration rules on each revision?

## Why it matters

An extra beat changes polling, sound writes and object transfer deadlines.

## What the references say

Official H §7 gives BSC control and cycle rules. Single-source S:537–571,1378–1397 and
D:268–291,514–517 give address windows and direct RAM optimizations without board timing.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Log reset mode pins and BSC writes. Time uncached bytes, words, longs, fills and DMA on
each chip select against WAIT, bus strobes and sync. Repeat with refresh and active video.

## Current implementation choice

`crates/top-arcade-psikyo-sh2` follows the bus controller registers that the game programs
(`src/bsc.rs`): width, waits, idle clocks and DRAM cycles per area. Area 0 is 32 bits wide.
Refresh, the WAIT pin and the kept row of RASD cost nothing. The CPU keeps the bus for a line
fill and for TAS, the DMAC for a unit or a burst. An address without a device reads 0 and is
counted.
